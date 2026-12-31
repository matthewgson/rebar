//! The main loop. Everything that happens becomes an event, handled one at a time on the main
//! thread; after each, the bars and the open menu are brought in step with the state.

use crate::bar::Bar;
use crate::config::{self, Config};
use crate::ffi::{Cf, Id, NIL, Point, Rect, Signal, Timer, animate, block, cfstr, class, msg, name, new, pooled, string, subclass};
use crate::json::Json;
use crate::look::{Name, Part, layout};
use crate::menu::{self, Act, Menu};
use crate::menus::{self, Extra, History};
use crate::state::{self, Cloud, State};
use crate::sys::audio::{self, Side};
use crate::sys::{banners, bluetooth, cover, input, menubar, net, power, spaces, stats, wifi};
use crate::text::Fonts;
use crate::theme::{MOVE, THEMES};
use crate::window::{Mouse, ghost, pointer, screens};
use crate::{clock, wm};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};

/// Something macOS says has changed. The news carries no details: they are read when it is handled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Topic {
    Front,
    Apps,
    Screens,
    Sleep,
    Wake,
    Input,
    Audio,
    Power,
    Net,
    Wifi,
    Bluetooth,
    /// A window of Rebar's no longer gets the keys.
    Keyboard,
    Spaces,
    /// The window with the notification banners moved, or Rebar may move it now.
    Banners,
    /// Apple's menu bar was hidden or brought back.
    MenuBar,
}

#[derive(Debug)]
pub enum Event {
    Changed(Topic),
    /// The main loop has started.
    Running,
    Mouse { window: usize, act: Mouse, at: Point },
    Key { code: u16, text: String },
    /// Return was pressed in the password field.
    Submit,
    /// A click somewhere that is not Rebar's.
    Outside,
    Clock,
    Stats,
    /// The blink of a chosen menu entry is over.
    Blinked,
    /// Windows have had their time to move.
    Settled,
    Wm(wm::News),
    Wifi(wifi::Reply),
    Bluetooth(bluetooth::Reply),
    Media { playing: bool, title: String, artist: String, app: &'static str },
    Cli { args: Vec<String>, reply: Sender<Result<String, String>> },
}

static QUEUE: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
static SIGNAL: OnceLock<Signal> = OnceLock::new();

pub fn post(e: Event) {
    QUEUE.lock().expect("not poisoned").push_back(e);
    if let Some(s) = SIGNAL.get() {
        s.poke();
    }
}
/// Report a change once, however often it is said before its turn comes: changes come in bursts.
pub fn changed(t: Topic) {
    forget(&mut QUEUE.lock().expect("not poisoned"), t);
    post(Event::Changed(t));
}
/// The last word counts: of wake, sleep and wake again, sleep must not be what remains.
fn forget(q: &mut VecDeque<Event>, t: Topic) {
    q.retain(|e| !matches!(e, Event::Changed(w) if *w == t));
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

extern "C" fn drain(_: Id) {
    let next = || QUEUE.lock().expect("not poisoned").pop_front();
    APP.with(|a| {
        // Some of macOS's calls run the main loop while they wait, and so come back here in the middle of
        // an event. What is new then stays in the queue, for the loop below to get to.
        let Ok(mut a) = a.try_borrow_mut() else { return };
        let Some(a) = a.as_mut() else { return };
        while let Some(e) = next() {
            pooled(|| a.handle(e));
        }
    });
}

struct App {
    config: Config,
    fonts: Fonts,
    state: State,
    extra: Extra,
    history: History,
    bars: Vec<Bar>,
    /// macOS's numbers for the displays, in its order.
    displays: Vec<u32>,
    menu: Menu,
    /// Whose menu is open, and on which bar.
    open: Option<(Name, usize)>,
    /// The slider that follows the pointer.
    dragging: Option<Side>,
    meter: stats::Meter,
    census: stats::Census,
    timers: [Timer; 4],
    /// Displays that an app has to itself, other than with macOS's full screen.
    taken: Vec<cover::Taken>,
    store: Option<net::Store>,
    wifi: Option<Sender<wifi::Ask>>,
    observer: Cf,
    location: Option<Cf>,
    clicks: Option<Cf>,
    /// Look once more for the cloud apps and the banners.
    again: bool,
    demo: bool,
}

/// How often the counters are read, in seconds.
const EVERY: f64 = 2.0;
/// Until an app that takes the display, or gives it back, has moved its windows.
const SETTLE: f64 = 0.25;

/// What macOS calls it when the app in front hides the menu bar.
const MENU_BAR: &str = "currentSystemPresentationOptions";
const FRONT: &str = "NSWorkspaceDidActivateApplicationNotification";

/// Run until told to quit.
pub fn run() -> Result<(), String> {
    // A mistake in the settings must not cost the whole bar.
    let config = config::load().or_else(|e| {
        eprintln!("rebar: {e}; using the built-in settings");
        config::read(config::BUILT_IN)
    })?;
    crate::ipc::serve()?;
    let app = msg!(Id; class(c"NSApplication"), c"sharedApplication");
    // macOS makes a starting program the active app, unless it is of the kind that cannot be. So Rebar
    // starts as that kind, and becomes one without a Dock icon, whose menus get the keys, once it runs.
    msg!(u8; app, c"setActivationPolicy:", isize = 2);
    SIGNAL.get_or_init(|| Signal::new(drain));
    pooled(|| {
        let a = App::new(config);
        APP.with_borrow_mut(|slot| *slot = Some(a));
    });
    post(Event::Running);
    msg!((); app, c"run");
    Ok(())
}

fn observer() -> Cf {
    macro_rules! says {
        ($n:ident, $t:expr) => {
            extern "C" fn $n(_: Id, _: Id, _: Id) {
                changed($t);
            }
        };
    }
    says!(front, Topic::Front);
    says!(screens, Topic::Screens);
    says!(sleep, Topic::Sleep);
    says!(wake, Topic::Wake);
    says!(source, Topic::Input);
    says!(location, Topic::Wifi);
    says!(unkey, Topic::Keyboard);
    says!(spaces, Topic::Spaces);
    says!(menubar, Topic::MenuBar);
    extern "C" fn trust(_: Id, _: Id, _: Id) {
        banners::news();
    }
    /// Of the two that `App::watch` asks for.
    extern "C" fn news(_: Id, _: Id, key: Id, _: Id, _: Id, _: Id) {
        changed(if string(key).as_deref() == Some(MENU_BAR) { Topic::Spaces } else { Topic::Apps });
    }
    extern "C" fn time(_: Id, _: Id, _: Id) {
        post(Event::Clock);
    }
    extern "C" fn submit(_: Id, _: Id, _: Id) {
        post(Event::Submit);
    }
    extern "C" fn media(_: Id, _: Id, n: Id) {
        let info = msg!(Id; n, c"userInfo");
        let get = |k: &str| if info.is_null() { None } else { string(msg!(Id; info, c"objectForKey:", Id = cfstr(k).id())) }.unwrap_or_default();
        let app = if string(msg!(Id; n, c"name")).is_some_and(|n| n.contains("spotify")) { "Spotify" } else { "Music" };
        post(Event::Media { playing: get("Player State") == "Playing", title: get("Name"), artist: get("Artist"), app });
    }
    let v = c"v@:@";
    let mut m: Vec<(&std::ffi::CStr, *const c_void, &std::ffi::CStr)> = vec![
        (c"front:", front as *const c_void, v),
        (c"screens:", screens as *const c_void, v),
        (c"sleep:", sleep as *const c_void, v),
        (c"wake:", wake as *const c_void, v),
        (c"spaces:", spaces as *const c_void, v),
        (c"trust:", trust as *const c_void, v),
        (c"unkey:", unkey as *const c_void, v),
        (c"menubar:", menubar as *const c_void, v),
        (c"source:", source as *const c_void, v),
        (c"time:", time as *const c_void, v),
        (c"submit:", submit as *const c_void, v),
        (c"media:", media as *const c_void, v),
        (c"locationManagerDidChangeAuthorization:", location as *const c_void, v),
        (c"observeValueForKeyPath:ofObject:change:context:", news as *const c_void, c"v@:@@@^v"),
    ];
    m.extend(wifi::EVENTS.map(|e| (e, wifi::heard as *const c_void, v)));
    m.extend(bluetooth::methods());
    subclass(c"NSObject", c"RebarObserver", &m);
    new(c"RebarObserver")
}

fn workspace() -> Id {
    msg!(Id; class(c"NSWorkspace"), c"sharedWorkspace")
}

impl App {
    fn new(config: Config) -> App {
        extern "C" fn clock(_: Id, _: Id) {
            post(Event::Clock);
        }
        extern "C" fn stats(_: Id, _: Id) {
            post(Event::Stats);
        }
        extern "C" fn blinked(_: Id, _: Id) {
            post(Event::Blinked);
        }
        extern "C" fn settled(_: Id, _: Id) {
            post(Event::Settled);
        }
        let demo = std::env::var_os("REBAR_DEMO").is_some();
        let mut made_up = state::demo();
        if width().is_some() {
            made_up.wm.spaces = ["1", "2", "3"].map(|n| wm::Space { name: n.into(), visible: n == "1", occupied: true, ..wm::Space::default() }).to_vec();
            made_up.wm.focused = "1".into();
        }
        let observer = observer();
        let mut a = App {
            fonts: Fonts::new(&config.font),
            menu: Menu::new(observer.id()),
            config,
            state: if demo { made_up } else { State::default() },
            extra: if demo { menus::demo() } else { Extra::default() },
            history: History::default(),
            bars: vec![],
            displays: vec![],
            open: None,
            dragging: None,
            meter: stats::Meter::new(),
            census: stats::Census::default(),
            // Being a little late with a reading lets macOS wake the processor for several things
            // at once. The clock may not be late.
            timers: [Timer::new(clock, 0.0), Timer::new(stats, 0.4), Timer::new(blinked, 0.0), Timer::new(settled, 0.05)],
            taken: vec![],
            store: None,
            wifi: None,
            observer,
            location: None,
            clicks: None,
            again: false,
            demo,
        };
        if demo {
            for i in 0..History::LEN {
                let w = |f: f64, p: f64| (0.5 + 0.5 * (i as f64 * f + p).sin()) * (0.5 + 0.5 * (i as f64 * 0.61 + p).cos());
                a.history.add(&stats::Load { cpu: (12.0 + 60.0 * w(0.13, 1.0)) as u32, ram: 0, net: Some((4e6 * w(0.09, 0.0), 1.5e6 * w(0.17, 2.0))) });
            }
        } else {
            a.watch();
        }
        a.screens();
        a
    }

    fn watch(&mut self) {
        let o = self.observer.id();
        let on = |center: Id, sel: &std::ffi::CStr, name: &str| {
            msg!((); center, c"addObserver:selector:name:object:", Id = o, Id = crate::ffi::sel(sel), Id = cfstr(name).id(), Id = NIL);
        };
        let work = msg!(Id; workspace(), c"notificationCenter");
        on(work, c"front:", FRONT);
        on(work, c"spaces:", "NSWorkspaceActiveSpaceDidChangeNotification");
        on(work, c"sleep:", "NSWorkspaceScreensDidSleepNotification");
        on(work, c"wake:", "NSWorkspaceScreensDidWakeNotification");
        on(work, c"wake:", "NSWorkspaceDidWakeNotification");
        let own = msg!(Id; class(c"NSNotificationCenter"), c"defaultCenter");
        on(own, c"unkey:", "NSWindowDidResignKeyNotification");
        on(own, c"screens:", "NSApplicationDidChangeScreenParametersNotification");
        on(own, c"time:", "NSSystemClockDidChangeNotification");
        on(own, c"time:", "NSSystemTimeZoneDidChangeNotification");
        let all = msg!(Id; class(c"NSDistributedNotificationCenter"), c"defaultCenter");
        for (sel, name) in [
            (c"source:", "com.apple.Carbon.TISNotifySelectedKeyboardInputSourceChanged"),
            (c"media:", "com.spotify.client.PlaybackStateChanged"),
            (c"media:", "com.apple.Music.playerInfo"),
            (c"trust:", "com.apple.accessibility.api"),
            (c"menubar:", menubar::CHANGED),
        ] {
            // Delivered at once, though Rebar is never the active app.
            msg!((); all, c"addObserver:selector:name:object:suspensionBehavior:", Id = o, Id = crate::ffi::sel(sel), Id = cfstr(name).id(), Id = NIL, usize = 4);
        }
        // Launch notifications leave out background apps; this list has them.
        msg!((); workspace(), c"addObserver:forKeyPath:options:context:", Id = o, Id = name!("runningApplications"), usize = 0, Id = NIL);
        msg!((); msg!(Id; class(c"NSApplication"), c"sharedApplication"), c"addObserver:forKeyPath:options:context:", Id = o, Id = name!("currentSystemPresentationOptions"), usize = 0, Id = NIL);
        audio::watch();
        power::watch();
        self.store = net::Store::watch();
        self.wifi = Some(wifi::start(o));
        bluetooth::start(o, false);
        wm::start();
        self.hide_menu_bar();
        self.read_all();
    }

    fn read_all(&mut self) {
        for t in [Topic::Front, Topic::Apps, Topic::Input, Topic::Audio, Topic::Power, Topic::Wifi, Topic::Net, Topic::Bluetooth, Topic::Banners, Topic::MenuBar] {
            self.read(t);
        }
        self.clock();
        self.sample();
    }

    fn read(&mut self, t: Topic) {
        let s = &mut self.state;
        match t {
            Topic::Front => {
                let a = msg!(Id; workspace(), c"frontmostApplication");
                // Never Rebar itself, should it ever become the active app. It does not hand that on: the window
                // manager would go to the other app's workspace.
                if !a.is_null() && msg!(i32; a, c"processIdentifier") != std::process::id() as i32 {
                    s.app = string(msg!(Id; a, c"localizedName")).unwrap_or_default();
                }
            }
            Topic::Apps => {
                // macOS's own list of apps is empty at times while it changes; the processes are certain.
                s.clouds = Cloud::ALL.map(|c| stats::running(&[c.app()]).is_some());
            }
            Topic::Input => s.input = input::current().unwrap_or_default(),
            Topic::Audio => s.audio = audio::read(),
            Topic::Power => s.battery = power::read(),
            Topic::Net => {
                if let Some(n) = &self.store {
                    s.net = n.read(if s.wifi.interface.is_empty() { "en0" } else { &s.wifi.interface });
                }
            }
            Topic::Wifi => self.ask_wifi(wifi::Ask::Link),
            Topic::Bluetooth => {
                bluetooth::start(self.observer.id(), false);
                s.bluetooth = bluetooth::read(bluetooth::found());
                // A device that has changed as asked is no longer busy.
                let done = |a: &String| !s.bluetooth.paired.iter().any(|d| d.address == *a && !d.connected) && !s.bluetooth.nearby.iter().any(|d| d.address == *a);
                if self.extra.busy.as_ref().is_some_and(done) && self.extra.code.is_none() {
                    self.extra.busy = None;
                }
            }
            // A hidden copy leaves them to the real one.
            Topic::Banners if !self.demo && !ghost() => {
                s.covered = self.config.banners && !banners::allowed();
                banners::settle(self.config.banners);
            }
            Topic::MenuBar if !self.demo => s.menu_bar = self.config.hide_menu_bar && menubar::shown(),
            Topic::MenuBar | Topic::Banners | Topic::Screens | Topic::Sleep | Topic::Wake | Topic::Keyboard | Topic::Spaces => {}
        }
    }
    /// Only at the start, and when the settings begin to ask for it: if the user brings the menu bar back
    /// in between, that is what they want. A hidden copy leaves it to the real one.
    fn hide_menu_bar(&self) {
        if self.config.hide_menu_bar && !self.demo && !ghost() && menubar::shown() {
            menubar::hide();
        }
    }
    fn ask_wifi(&self, a: wifi::Ask) {
        if let Some(w) = &self.wifi {
            let _ = w.send(a);
        }
    }
    fn clock(&mut self) {
        if self.demo {
            return;
        }
        self.state.clock = clock::format(&self.config.clock);
        self.timers[0].fire_in(Some(clock::next(&self.config.clock) + 0.01));
    }
    fn sample(&mut self) {
        self.state.load = self.meter.sample(self.state.net.interface.as_deref());
        self.history.add(&self.state.load);
        self.timers[1].fire_in(Some(EVERY));
        if std::mem::take(&mut self.again) {
            self.read(Topic::Apps);
            self.read(Topic::Banners);
        }
        if matches!(self.open, Some((Name::Cpu | Name::Ram, _))) {
            self.extra.apps = self.census.take();
            self.extra.memory = self.meter.memory();
        }
    }

    /// Make a bar for each screen.
    fn screens(&mut self) {
        self.close();
        let mut now = screens();
        if let Some(w) = width() {
            now.truncate(1);
            now.iter_mut().for_each(|s| (s.frame.w, s.notch) = (w, None));
        }
        self.displays = now.iter().map(|s| s.id).collect();
        self.bars.retain(|b| now.contains(&b.screen));
        for s in &now {
            if !self.bars.iter().any(|b| b.screen == *s) {
                self.bars.push(Bar::new(s, self.config.theme));
            }
        }
        self.spaces();
        self.show(0.0);
    }

    /// No bar over a full-screen app. macOS announces a change of Space; the look at every reading of
    /// the counters is in case that is missed.
    fn spaces(&mut self) {
        let mut full = spaces::full(&self.displays);
        self.taken = cover::now(&self.displays, &self.taken);
        full.extend(self.taken.iter().map(|t| t.0));
        if self.open.is_some_and(|(_, bar)| self.bars.get(bar).is_some_and(|b| !b.hidden && full.contains(&b.screen.id))) {
            self.close();
        }
        for b in &mut self.bars {
            b.hide(full.contains(&b.screen.id));
        }
    }

    /// Bring everything on screen in step with the state.
    fn show(&mut self, secs: f64) {
        for b in &mut self.bars {
            let fonts = &mut self.fonts;
            let islands = layout(&self.config, &self.state, b.screen.id, b.screen.frame.w, b.screen.notch, &mut |w| fonts.width(w));
            animate(secs, || b.show(&islands, &mut self.fonts, self.config.theme));
        }
        if let Some((name, _)) = self.open {
            match menus::rows(name, &self.state, &self.extra, &self.history, &self.config.theme) {
                Some((rows, least)) => {
                    let w = menu::width(&rows, least, &mut self.fonts);
                    self.menu.update(rows, w, &mut self.fonts, self.config.theme);
                }
                None => self.close(),
            }
        }
    }

    fn handle(&mut self, e: Event) {
        match e {
            Event::Changed(Topic::Screens) => {
                // macOS makes the window of the banners anew, a little later.
                self.again = true;
                let (before, now) = (self.displays.clone(), screens());
                // Also said when the Dock or the menu bar changes. macOS may have moved the bars even so.
                if before.iter().eq(now.iter().map(|s| &s.id)) && now.iter().all(|s| self.bars.iter().any(|b| b.screen == *s)) {
                    return self.bars.iter().for_each(Bar::settle);
                }
                self.screens();
                if self.displays != before && !self.demo && !ghost() {
                    wm::displays_changed();
                }
                return;
            }
            // With the screens dark, nothing is read or drawn.
            Event::Changed(Topic::Sleep) => {
                self.close();
                self.timers[..2].iter().for_each(|t| t.fire_in(None));
                return;
            }
            // Something else took the keyboard. Not so if one menu has just made way for another.
            Event::Changed(Topic::Keyboard) => {
                if self.open.is_some() && !self.menu.window.has_keyboard() {
                    self.close();
                }
                return;
            }
            Event::Running => {
                if !ghost() {
                    msg!(u8; msg!(Id; class(c"NSApplication"), c"sharedApplication"), c"setActivationPolicy:", isize = 1);
                }
                return;
            }
            Event::Changed(Topic::Spaces) => {
                self.timers[3].fire_in(Some(SETTLE));
                return self.spaces();
            }
            Event::Settled => return self.spaces(),
            Event::Changed(Topic::Banners) => {
                let before = self.state.covered;
                self.read(Topic::Banners);
                if self.state.covered == before {
                    return;
                }
            }
            Event::Changed(Topic::Wake) => {
                self.read_all();
                // A display may have come or gone in the meantime.
                changed(Topic::Screens);
            }
            Event::Changed(t) => {
                // An app that quits is still a process for a moment: look again with the next reading.
                self.again |= t == Topic::Apps;
                let before = self.state.app.clone();
                self.read(t);
                if t == Topic::Front {
                    self.timers[3].fire_in(Some(SETTLE));
                    self.spaces();
                }
                if t == Topic::Front && before != self.state.app {
                    self.close();
                }
            }
            Event::Mouse { window, act, at } => return self.mouse(window, act, at),
            Event::Key { code, text } => return self.key(code, &text),
            Event::Submit => {
                if let Some((ssid, f)) = &self.menu.field {
                    let (ssid, password) = (ssid.clone(), f.text());
                    if !password.is_empty() {
                        self.join(ssid, Some(password));
                    }
                }
            }
            Event::Outside | Event::Blinked => return self.close(),
            Event::Clock => {
                self.clock();
                // In case a move was missed.
                self.read(Topic::Banners);
            }
            Event::Stats => {
                self.sample();
                self.spaces();
            }
            Event::Wm(n) => {
                let before = self.state.wm.clone();
                let w = &mut self.state.wm;
                match n {
                    wm::News::Focus(f) => w.focus(&f),
                    wm::News::Mode(m) => w.mode = m,
                    wm::News::State(s) => *w = s,
                    wm::News::Gone => *w = wm::State::default(),
                }
                for s in &mut w.spaces {
                    if let wm::Monitor::Nth(n) = s.monitor {
                        s.monitor = self.displays.get(n.wrapping_sub(1)).map_or(wm::Monitor::Unknown, |id| wm::Monitor::Id(*id));
                    }
                }
                if self.state.wm == before {
                    return;
                }
                // As with a click elsewhere: the menu belonged to what was on screen.
                if !before.focused.is_empty() && before.focused != self.state.wm.focused {
                    self.close();
                }
                return self.show(MOVE);
            }
            Event::Wifi(r) => self.wifi_reply(r),
            Event::Bluetooth(r) => self.bluetooth_reply(r),
            Event::Media { playing, title, artist, app } => {
                let label = if artist.is_empty() { title } else { format!("{title} - {artist}") };
                if playing && !label.is_empty() {
                    self.state.media = Some((label, app.into()));
                } else if self.state.media.as_ref().is_some_and(|m| m.1 == app) {
                    // Not when the other player stops, or is only opened.
                    self.state.media = None;
                }
            }
            Event::Cli { args, reply } => {
                let r = self.command(&args);
                let _ = reply.send(r);
            }
        }
        self.show(0.0);
    }

    fn wifi_reply(&mut self, r: wifi::Reply) {
        let x = &mut self.extra;
        match r {
            wifi::Reply::Link(l) => {
                // A network without a name means that macOS keeps them all to itself.
                let withheld = if l.joined { l.ssid.is_none() } else { x.withheld };
                let allowed = std::mem::replace(&mut x.withheld, withheld) && !withheld;
                let other = self.state.wifi.interface != l.interface;
                self.state.wifi = l;
                // The address was read before it was known which interface has the Wi-Fi.
                if other {
                    self.read(Topic::Net);
                }
                if allowed && matches!(self.open, Some((Name::Wifi, _))) {
                    self.ask_wifi(wifi::Ask::Scan);
                }
            }
            wifi::Reply::Networks(None) => x.withheld = true,
            wifi::Reply::Networks(Some(n)) => {
                x.withheld = false;
                // An empty answer after a full one is a scan that was cut short.
                if !n.is_empty() || x.networks.is_none() {
                    x.networks = Some(n);
                }
            }
            wifi::Reply::Joined { ssid, error } => {
                if x.joining.as_ref() == Some(&ssid) {
                    x.joining = None;
                }
                let Some(e) = error else {
                    (x.password, x.wifi_error) = (None, None);
                    return;
                };
                let secret = x.networks.iter().flatten().any(|n| n.ssid == ssid && n.lock == wifi::Lock::Password);
                // Joining a known network without its password was only an attempt: ask for it now.
                if secret && x.password.as_ref() != Some(&ssid) {
                    x.password = Some(ssid);
                } else {
                    x.wifi_error = Some((ssid, e));
                }
            }
        }
    }
    fn join(&mut self, ssid: String, password: Option<String>) {
        self.extra.joining = Some(ssid.clone());
        self.extra.wifi_error = None;
        self.ask_wifi(wifi::Ask::Join { ssid, password });
    }

    fn bluetooth_reply(&mut self, r: bluetooth::Reply) {
        use bluetooth::Reply::*;
        let x = &mut self.extra;
        match r {
            Connected { address, ok } | Paired { address, ok } => {
                (x.busy, x.code) = (None, None);
                x.bluetooth_error = (!ok).then(|| (address, "It did not answer. Is it on and near?".into()));
                self.read(Topic::Bluetooth);
            }
            Searched => {
                x.searching = false;
                bluetooth::rest();
            }
            code => x.code = Some(code),
        }
    }

    // --- Menus --------------------------------------------------------------------------------

    fn open(&mut self, name: Name, bar: usize) {
        self.close();
        let Some(b) = self.bars.get(bar) else { return };
        let (part, screen) = (Part::Item(name), b.screen.clone());
        let Some(span) = b.span(&part) else { return };
        if !self.demo {
            let x = &mut self.extra;
            (x.password, x.wifi_error, x.bluetooth_error, x.month) = (None, None, None, 0);
            (x.themes, x.unsaved) = (false, false);
            match name {
                Name::Wifi => {
                    self.ask_wifi(wifi::Ask::Link);
                    self.ask_wifi(wifi::Ask::Scan);
                }
                Name::Cpu | Name::Ram => {
                    self.extra.apps = self.census.take();
                    self.extra.memory = self.meter.memory();
                    // A share of the processor takes two looks.
                    self.timers[1].fire_in(Some(0.5));
                }
                Name::Input => self.extra.sources = input::all(),
                Name::Battery => self.read(Topic::Power),
                Name::Bluetooth => {
                    self.read(Topic::Bluetooth);
                    if self.state.bluetooth.access == bluetooth::Access::Allowed {
                        bluetooth::look_up();
                    }
                }
                _ => {}
            }
        }
        let Some((rows, least)) = menus::rows(name, &self.state, &self.extra, &self.history, &self.config.theme) else { return };
        let w = menu::width(&rows, least, &mut self.fonts);
        self.menu.show(rows, w, span, &screen, &mut self.fonts, self.config.theme);
        self.menu.window.take_keyboard();
        self.open = Some((name, bar));
        self.bars[bar].set_open(Some(part), &mut self.fonts);
        if !ghost() {
            static OUTSIDE: OnceLock<usize> = OnceLock::new();
            extern "C" fn outside(_: Id, _: Id) {
                post(Event::Outside);
            }
            let b = *OUTSIDE.get_or_init(|| block(outside) as usize) as Id;
            // Clicks in other apps, of all buttons. Listening costs something, so only while open.
            self.clicks = Cf::keep(msg!(Id; class(c"NSEvent"), c"addGlobalMonitorForEventsMatchingMask:handler:", usize = 1 << 1 | 1 << 3 | 1 << 25, Id = b));
        }
        self.show(0.0);
    }

    fn close(&mut self) {
        let Some((_, bar)) = self.open.take() else { return };
        self.dragging = None;
        self.menu.hide();
        self.timers[2].fire_in(None);
        if let Some(c) = self.clicks.take() {
            msg!((); class(c"NSEvent"), c"removeMonitor:", Id = c.id());
        }
        // What a search has found is not there for long.
        if self.extra.searching || !self.state.bluetooth.nearby.is_empty() {
            self.extra.searching = false;
            bluetooth::search(false);
            self.state.bluetooth.nearby.clear();
        }
        if !self.demo {
            self.extra.apps.clear();
        }
        if let Some(b) = self.bars.get_mut(bar) {
            b.set_open(None, &mut self.fonts);
        }
    }

    // --- Pointer and keyboard ------------------------------------------------------------------

    fn mouse(&mut self, window: usize, act: Mouse, at: Point) {
        if window == self.menu.window.key() {
            return self.menu_mouse(act, at);
        }
        let Some(bar) = self.bars.iter().position(|b| b.window.key() == window) else { return };
        let part = self.bars[bar].at(at).filter(|_| act != Mouse::Leave);
        self.bars[bar].point(part.clone(), &mut self.fonts);
        let name = match &part {
            Some(Part::Item(n)) => Some(*n),
            Some(Part::Up) => Some(Name::Net),
            _ => None,
        };
        match act {
            // With a menu open, moving to another item opens that one, as in the menu bar.
            Mouse::Move => {
                if let (Some((open, on)), Some(n)) = (self.open, name)
                    && (open != n || on != bar)
                    && menus::rows(n, &self.state, &self.extra, &self.history, &self.config.theme).is_some()
                {
                    self.open(n, bar);
                }
            }
            Mouse::Down => match part {
                Some(Part::Workspace(w)) if self.demo => {
                    self.state.app = match w.as_str() { "1" => "Ghostty", "2" => "Safari", _ => "Music" }.into();
                    self.state.wm.focus(&w);
                    self.show(MOVE);
                }
                Some(Part::Workspace(w)) => wm::run(vec!["workspace".into(), w]),
                Some(_) if self.open == name.map(|n| (n, bar)) => self.close(),
                Some(p) => {
                    let n = name.unwrap_or(Name::Net);
                    self.open(n, bar);
                    if self.open.is_none() {
                        self.bars[bar].flash(&p);
                        self.click(n);
                    }
                }
                None => self.close(),
            },
            Mouse::Alternate if name == Some(Name::Sound) => self.act(Act::Mute(Side::Output, !self.state.audio.output.muted)),
            Mouse::Wheel(_, fingers) if name == Some(Name::Sound) => {
                if let Some(v) = self.state.audio.output.volume {
                    self.volume(Side::Output, v + fingers as f32 * 0.002);
                }
            }
            _ => {}
        }
    }

    /// Items that do something instead of opening a menu.
    fn click(&self, name: Name) {
        if self.demo {
            return;
        }
        match name {
            Name::Cloud(c) => {
                let running = self.state.clouds[Cloud::ALL.iter().position(|a| *a == c).unwrap_or(0)];
                match folder(c).filter(|_| running) {
                    Some(f) => open_url(&file_url(&f)),
                    None => spawn(&["open", "-a", c.app()]),
                }
            }
            Name::Media => {
                if let Some((_, app)) = &self.state.media {
                    spawn(&["open", "-a", app]);
                }
            }
            _ => {}
        }
    }

    fn menu_mouse(&mut self, act: Mouse, at: Point) {
        match act {
            Mouse::Move => self.menu.point(Some(at)),
            Mouse::Leave => self.menu.point(None),
            Mouse::Wheel(dy, _) => match self.menu.slider(at) {
                Some((side, _)) => {
                    let h = if side == Side::Output { &self.state.audio.output } else { &self.state.audio.input };
                    if let Some(v) = h.volume {
                        self.volume(side, v - dy as f32 * 0.002);
                    }
                }
                None => {
                    self.menu.scroll(dy);
                    self.menu.point(Some(at));
                }
            },
            Mouse::Down => {
                if let Some((side, v)) = self.menu.slider(at) {
                    self.dragging = Some(side);
                    self.volume(side, v);
                }
            }
            Mouse::Drag => match self.dragging {
                Some(side) => self.volume(side, self.menu.value(at)),
                None => self.menu.point(Some(at)),
            },
            // On release, so pressing, sliding to an entry and letting go works too.
            Mouse::Up => {
                if self.dragging.take().is_none()
                    && let Some(a) = self.menu.click(at)
                {
                    self.act(a);
                }
            }
            Mouse::Alternate => {}
        }
    }

    fn volume(&mut self, side: Side, v: f32) {
        if !self.demo {
            audio::set_volume(side, v);
        }
        // Shown at once; the device confirms in its own time.
        let h = if side == Side::Output { &mut self.state.audio.output } else { &mut self.state.audio.input };
        h.volume = h.volume.map(|_| v.clamp(0.0, 1.0));
        h.muted = h.muted && v <= 0.0;
        self.show(0.0);
    }

    fn key(&mut self, code: u16, text: &str) {
        match (code, text) {
            (53, _) => {
                // Escape leaves the password first, then the menu.
                if self.extra.password.take().is_some() {
                    self.extra.wifi_error = None;
                    return self.show(0.0);
                }
                self.close();
            }
            (125, _) | (_, "j") => self.menu.step(1),
            (126, _) | (_, "k") => self.menu.step(-1),
            (36 | 76, _) | (_, " ") => {
                if let Some(a) = self.menu.chosen() {
                    self.act(a);
                }
            }
            (123 | 124, _) | (_, "h" | "l") => {
                let up = code == 124 || text == "l";
                match self.open {
                    Some((Name::Clock, _)) => self.act(Act::Month(if up { 1 } else { -1 })),
                    Some((Name::Sound, _)) => {
                        if let Some(v) = self.state.audio.output.volume {
                            self.volume(Side::Output, v + if up { 0.05 } else { -0.05 });
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn act(&mut self, a: Act) {
        // Made-up data must not lead to real changes.
        if self.demo {
            return self.pretend(a);
        }
        if a.closes() {
            self.menu.press();
            self.timers[2].fire_in(Some(0.11));
        }
        match a {
            Act::Run(c) => spawn(&c.iter().map(String::as_str).collect::<Vec<_>>()),
            Act::Open(u) => open_url(&u),
            Act::Copy(t) => {
                let p = msg!(Id; class(c"NSPasteboard"), c"generalPasteboard");
                msg!(isize; p, c"clearContents");
                msg!(u8; p, c"setString:forType:", Id = cfstr(&t).id(), Id = name!("public.utf8-plain-text"));
            }
            Act::WifiPower(on) => {
                self.state.wifi.on = on;
                self.extra.networks = None;
                self.ask_wifi(wifi::Ask::Power(on));
                self.ask_wifi(wifi::Ask::Scan);
            }
            Act::WifiJoin(ssid) => {
                let locked = self.extra.networks.iter().flatten().any(|n| n.ssid == ssid && !n.known && n.lock == wifi::Lock::Password);
                self.extra.wifi_error = None;
                if locked {
                    self.extra.password = Some(ssid);
                } else {
                    self.extra.password = None;
                    self.join(ssid, None);
                }
            }
            Act::AllowLocation => self.allow_location(),
            Act::BluetoothPower(on) => {
                self.state.bluetooth.on = on;
                bluetooth::power(on);
            }
            Act::BluetoothLink(address, on) => {
                (self.extra.busy, self.extra.bluetooth_error) = (Some(address.clone()), None);
                if on { bluetooth::connect(&address) } else { bluetooth::disconnect(&address) }
            }
            Act::BluetoothSearch(on) => {
                self.extra.searching = on;
                bluetooth::search(on);
            }
            Act::BluetoothPair(address) => {
                (self.extra.busy, self.extra.bluetooth_error) = (Some(address.clone()), None);
                bluetooth::pair(&address);
            }
            Act::BluetoothConfirm(same) => {
                self.extra.code = None;
                bluetooth::confirm(same);
            }
            Act::AllowBluetooth => match bluetooth::access() {
                bluetooth::Access::Denied => open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth"),
                _ => bluetooth::start(self.observer.id(), true),
            },
            Act::AllowBanners => {
                // macOS lists Rebar there, switched off, as soon as it starts, and may then not ask.
                banners::ask();
                open_url("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility");
            }
            Act::HideMenuBar => {
                if !menubar::hide() {
                    open_url(menubar::SETTINGS);
                }
                self.read(Topic::MenuBar);
            }
            Act::Mute(side, on) => audio::set_muted(side, on),
            Act::Device(side, id) => audio::choose(side, id),
            Act::InputSource(id) => input::select(&id),
            Act::Month(by) => self.extra.month += by,
            Act::Themes => self.extra.themes = !self.extra.themes,
            Act::Theme(name) => {
                let new = config::set_theme(name).and_then(|()| config::load());
                self.extra.unsaved = new.is_err();
                match new {
                    Ok(c) => self.adopt(c),
                    Err(e) => eprintln!("rebar: {e}"),
                }
            }
        }
        self.show(0.0);
    }

    fn adopt(&mut self, c: Config) {
        let before = std::mem::replace(&mut self.config, c);
        if before.font != self.config.font {
            self.fonts = Fonts::new(&self.config.font);
            // Bars redraw a word only when it changes: new ones, or most of them keep the old font.
            self.bars.clear();
            self.screens();
        }
        self.clock();
        self.read(Topic::Banners);
        if !before.hide_menu_bar {
            self.hide_menu_bar();
        }
        self.read(Topic::MenuBar);
    }

    /// What a click does to made-up data: it looks the same, and nothing on this Mac changes.
    fn pretend(&mut self, a: Act) {
        let s = &mut self.state;
        match a {
            Act::WifiPower(on) => s.wifi.on = on,
            Act::WifiJoin(ssid) => s.wifi.ssid = Some(ssid),
            Act::BluetoothPower(on) => s.bluetooth.on = on,
            Act::BluetoothLink(address, on) => s.bluetooth.paired.iter_mut().filter(|d| d.address == address).for_each(|d| d.connected = on),
            Act::Mute(Side::Output, on) => s.audio.output.muted = on,
            Act::Mute(Side::Input, on) => s.audio.input.muted = on,
            Act::Device(Side::Output, id) => s.audio.output.current = id,
            Act::Device(Side::Input, id) => s.audio.input.current = id,
            Act::Month(by) => self.extra.month += by,
            Act::Themes => self.extra.themes = !self.extra.themes,
            Act::Theme(name) => self.config.theme = THEMES.into_iter().find(|t| t.name == name).unwrap_or_default(),
            _ => {}
        }
        self.show(0.0);
    }

    /// The question is macOS's own. Once it has been answered with no, only System Settings can change it.
    fn allow_location(&mut self) {
        let o = self.observer.id();
        let l = self.location.get_or_insert_with(|| {
            let l = new(c"CLLocationManager");
            msg!((); l.id(), c"setDelegate:", Id = o);
            l
        });
        match msg!(i32; l.id(), c"authorizationStatus") {
            0 => msg!((); l.id(), c"requestWhenInUseAuthorization"),
            1 | 2 => open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_LocationServices"),
            _ => self.ask_wifi(wifi::Ask::Scan),
        }
    }

    // --- Command line ----------------------------------------------------------------------------

    fn command(&mut self, args: &[String]) -> Result<String, String> {
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        match words[..] {
            ["quit"] => {
                self.close();
                self.bars.clear();
                // Putting the banners back is a move too, which may not bring them down again.
                self.config.banners = false;
                self.read(Topic::Banners);
                // After the answer has gone out.
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    std::process::exit(0);
                });
                Ok(String::new())
            }
            ["reload"] => {
                let c = config::load()?;
                self.close();
                self.adopt(c);
                Ok(String::new())
            }
            ["menu"] => {
                self.close();
                Ok(String::new())
            }
            ["menu", n] => {
                let name = Name::parse(n).ok_or(format!("no item '{n}'"))?;
                let p = pointer();
                let bar = self.bars.iter().position(|b| b.screen.holds(p)).unwrap_or(0);
                if self.open == Some((name, bar)) {
                    self.close();
                    return Ok(String::new());
                }
                self.open(name, bar);
                if self.open.is_some() { Ok(String::new()) } else { Err(format!("'{n}' is not on the bar or has no menu")) }
            }
            ["status"] => Ok(self.status()),
            // For tests: the hidden windows get nothing from the real mouse.
            ["mouse", window, act, x, y] if ghost() => {
                let at = Point { x: x.parse().map_err(|_| "bad x")?, y: y.parse().map_err(|_| "bad y")? };
                let act = match act {
                    "move" => Mouse::Move,
                    "leave" => Mouse::Leave,
                    "down" => Mouse::Down,
                    "alternate" => Mouse::Alternate,
                    "drag" => Mouse::Drag,
                    "up" => Mouse::Up,
                    "wheel" => Mouse::Wheel(20.0, 20.0),
                    _ => return Err("no such act".into()),
                };
                let window = if window == "menu" { self.menu.window.key() } else { self.bars.first().ok_or("no bar")?.window.key() };
                self.mouse(window, act, at);
                Ok(String::new())
            }
            // The same by places on the screen, from its top left, and where on the screen something is.
            ["pointer", act, x, y] if ghost() => {
                let p = Point { x: x.parse().map_err(|_| "bad x")?, y: y.parse().map_err(|_| "bad y")? };
                let b = self.bars.first().ok_or("no bar")?;
                let (s, m) = (b.screen.frame, self.menu.window.frame());
                let (bar, menu) = (b.window.key(), self.menu.window.key());
                let at = Point { x: s.x + p.x - m.x, y: p.y - (s.y + s.h - m.y - m.h) };
                let over = self.open.is_some() && Rect::new(0.0, 0.0, m.w, m.h).has(at);
                let act = match act { "down" => Mouse::Down, "up" => Mouse::Up, "drag" => Mouse::Drag, _ => Mouse::Move };
                let ((to, at), left) = if over { ((menu, at), bar) } else { ((bar, p), menu) };
                self.mouse(left, Mouse::Leave, p);
                self.mouse(to, act, at);
                Ok(String::new())
            }
            ["find", what] if ghost() => {
                let b = self.bars.first().ok_or("no bar")?;
                let part = Name::parse(what).map_or(Part::Workspace(what.into()), Part::Item);
                let (s, m) = (b.screen.frame, self.menu.window.frame());
                let on_bar = b.span(&part).map(|(l, r)| Point { x: (l + r) / 2.0, y: 19.0 });
                let in_menu = || self.menu.find(what).map(|p| Point { x: m.x - s.x + p.x, y: s.y + s.h - m.y - m.h + p.y });
                on_bar.or_else(in_menu).map(|p| format!("{} {}", p.x, p.y)).ok_or("not there".into())
            }
            ["key", code, text] if ghost() => {
                self.key(code.parse().map_err(|_| "bad code")?, text);
                Ok(String::new())
            }
            _ => Err(format!("unknown command '{}'; see rebar help", words.join(" "))),
        }
    }

    /// For finding out why something is not shown.
    fn status(&self) -> String {
        let s = &self.state;
        let bars = self.bars.iter().map(|b| format!("bar: window {} on screen {}, {:?}, notch {:?}{}", b.window.number(), b.screen.id, b.screen.frame, b.screen.notch, if b.hidden { ", hidden for a full-screen app" } else { "" }));
        let mut out: Vec<String> = bars.collect();
        if let Some((n, _)) = self.open {
            out.push(format!("menu: {n:?}, window {}, {} active rows", self.menu.window.number(), self.menu.responds()));
        }
        let spaces = s.wm.spaces.iter().filter(|w| w.occupied || w.visible).map(|w| format!("{} on {:?}{}{}", w.name, w.monitor, if w.visible { ", visible" } else { "" }, if w.occupied { "" } else { ", empty" }));
        out.push(format!("workspaces: {} in all, focus {}, mode {}; {}", s.wm.spaces.len(), s.wm.focused, s.wm.mode, spaces.collect::<Vec<_>>().join("; ")));
        out.push(format!("load: {:?}", s.load));
        out.push(format!("network: {:?}", s.net));
        out.push(format!("wifi: {:?}", s.wifi));
        out.push(format!("scan: {}", self.extra.networks.as_ref().map_or(if self.extra.withheld { "names withheld".into() } else { "none yet".into() }, |n| format!("{} networks, {} known", n.len(), n.iter().filter(|n| n.known).count()))));
        out.push(format!("bluetooth: {:?}", s.bluetooth));
        out.push(format!("sound: {:?}", s.audio));
        out.push(format!("battery: {:?}", s.battery));
        out.push(format!("banners: {}", if !self.config.banners { "left alone".into() } else if s.covered { "not allowed".into() } else { banners::now().map_or("no window".into(), |y| format!("{y} lower")) }));
        out.push(format!("menu bar: {}", if menubar::shown() { "shown" } else { "hidden" }));
        out.push(format!("input: {:?}, app: {}, clouds: {:?}, media: {:?}", s.input, s.app, s.clouds, s.media));
        out.join("\n")
    }
}

/// `REBAR_DEMO=1120`: one made-up display of that width, for recording the demo.
fn width() -> Option<f64> {
    std::env::var("REBAR_DEMO").ok()?.parse().ok().filter(|w| *w > 100.0)
}

fn spawn(args: &[&str]) {
    let Some((program, rest)) = args.split_first() else { return };
    if let Ok(mut c) = std::process::Command::new(program).args(rest).spawn() {
        // Collect it when it ends, or it stays around as a zombie.
        std::thread::spawn(move || c.wait());
    }
}

fn open_url(u: &str) {
    let url = msg!(Id; class(c"NSURL"), c"URLWithString:", Id = cfstr(u).id());
    if !url.is_null() {
        msg!(u8; workspace(), c"openURL:", Id = url);
    }
}

/// A cloud app's folder, from names alone. Looking inside would make macOS ask whether Rebar may
/// see those files; Finder opens the folder with its own rights.
fn folder(c: Cloud) -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let start = match c {
        Cloud::Dropbox => {
            return dropbox(&std::fs::read_to_string(format!("{home}/.dropbox/info.json")).ok()?);
        }
        Cloud::Google => "GoogleDrive-",
        Cloud::OneDrive => "OneDrive-",
    };
    let dir = format!("{home}/Library/CloudStorage");
    let mut all: Vec<String> = std::fs::read_dir(&dir).ok()?.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with(start)).collect();
    all.sort();
    all.first().map(|n| format!("{dir}/{n}"))
}

/// The folder of the first account. Letters beyond ASCII are escaped in there.
fn dropbox(info: &str) -> Option<String> {
    if let Json::Map(accounts) = Json::parse(info)? { accounts.iter().find_map(|a| a.1.text("path")) } else { None }
}

fn file_url(path: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
    let path: String = path.bytes().map(|b| if plain(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("file://{path}/")
}

/// Whether anything is wrong with the way numbers cross into Objective-C.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(file_url("/Volumes/A 8TB/50% #1"), "file:///Volumes/A%208TB/50%25%20%231/");
    }

    #[test]
    fn the_folder_of_dropbox() {
        let info = r#"{"personal": {"host": 7, "path": "/Users/me/B\u00fccher/Dropbox", "is_team": false}, "business": {"path": "/x"}}"#;
        assert_eq!(dropbox(info).as_deref(), Some("/Users/me/Bücher/Dropbox"));
        assert!(dropbox("{}").is_none() && dropbox("").is_none());
    }

    #[test]
    fn the_last_news_counts() {
        let mut q = VecDeque::new();
        for t in [Topic::Wake, Topic::Sleep, Topic::Audio, Topic::Wake] {
            forget(&mut q, t);
            q.push_back(Event::Changed(t));
        }
        let left: Vec<Topic> = q.iter().filter_map(|e| if let Event::Changed(t) = e { Some(*t) } else { None }).collect();
        assert_eq!(left, [Topic::Sleep, Topic::Audio, Topic::Wake]);
    }

    #[test]
    fn numbers_cross_over() {
        let n = msg!(Id; class(c"NSNumber"), c"numberWithDouble:", f64 = 2.5);
        assert_eq!(crate::ffi::number(n), Some(2.5));
        assert!(!screens().is_empty());
    }
}
