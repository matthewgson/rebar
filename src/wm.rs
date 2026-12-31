//! Workspaces, from the window manager's own socket: Tilescape's, or AeroSpace's.
//!
//! Tilescape sends everything there is to know whenever some of it changes (`workspaces-changed`).
//! AeroSpace says only that something changed, and is then asked. A window manager that can do
//! neither is asked once a second.
//!
//! The protocol: each side sends a version number, then messages of a length and that much JSON.
//! All numbers are 4 bytes, little endian.

use crate::app::{Event, post};
use crate::json::{Json, quote};
use std::cell::Cell;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Monitor {
    #[default]
    Unknown,
    /// macOS's number for the display.
    Id(u32),
    /// Its place in macOS's list of screens, from 1.
    Nth(usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Space {
    pub name: String,
    pub monitor: Monitor,
    /// It is the one its monitor shows.
    pub visible: bool,
    pub occupied: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// All workspaces, in the window manager's order.
    pub spaces: Vec<Space>,
    pub focused: String,
    pub mode: String,
}

impl State {
    /// The ones worth a place on a display's bar: its own, if they have windows or are on show. One
    /// whose display is not known is on every bar.
    pub fn on(&self, display: u32) -> impl Iterator<Item = &Space> {
        self.spaces.iter().filter(move |s| match s.monitor {
            Monitor::Id(d) => d == display && (s.occupied || s.visible),
            _ => s.occupied || s.name == self.focused,
        })
    }
    /// Whether the display has the keyboard. If that is not known, all do.
    pub fn focus_on(&self, display: u32) -> bool {
        self.focused_space().is_none_or(|s| if let Monitor::Id(d) = s.monitor { d == display } else { true })
    }
    pub fn focused_space(&self) -> Option<&Space> {
        self.spaces.iter().find(|s| s.name == self.focused)
    }
    /// Move the focus ahead of the window manager's full answer.
    pub fn focus(&mut self, name: &str) {
        self.focused = name.into();
        let i = self.spaces.iter().position(|s| s.name == name).unwrap_or_else(|| {
            // New: in its place, as the window manager lists 1 to 9, then letters.
            let i = self.spaces.iter().position(|s| *s.name > *name).unwrap_or(self.spaces.len());
            self.spaces.insert(i, Space { name: name.into(), ..Space::default() });
            i
        });
        let on = self.spaces[i].monitor;
        for s in self.spaces.iter_mut().filter(|s| s.monitor == on) {
            s.visible = s.name == name;
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum News {
    /// Focus moved: known at once, before the rest has been looked up.
    Focus(String),
    Mode(String),
    State(State),
    Gone,
}

const VERSION: u32 = 1;
const EVERYTHING: &str = "workspaces-changed";
const EVENTS: [&str; 5] = ["subscribe", "focused-workspace-changed", "focus-changed", "mode-changed", "window-detected"];

fn socket() -> String {
    std::env::var("REBAR_WM").unwrap_or_else(|_| format!("/tmp/bobko.aerospace-{}.sock", std::env::var("USER").unwrap_or_default()))
}

struct Link {
    s: UnixStream,
    buf: Vec<u8>,
}

impl Link {
    fn open(path: &str) -> Result<Link> {
        let mut s = UnixStream::connect(path)?;
        s.set_write_timeout(Some(Duration::from_secs(2)))?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.write_all(&VERSION.to_le_bytes())?;
        let mut v = [0u8; 4];
        s.read_exact(&mut v)?;
        if u32::from_le_bytes(v) != VERSION {
            return Err(Error::other("another protocol version"));
        }
        Ok(Link { s, buf: vec![] })
    }
    fn send(&mut self, args: &[&str]) -> Result<()> {
        let list: Vec<String> = args.iter().map(|a| quote(a)).collect();
        let j = format!(r#"{{"args":[{}],"stdin":"","windowId":null,"workspace":null}}"#, list.join(","));
        let mut m = (j.len() as u32).to_le_bytes().to_vec();
        m.extend(j.bytes());
        self.s.write_all(&m)
    }
    /// The next message, or `None` if none came within `wait`. A message that has come in part
    /// stays in the buffer.
    fn next(&mut self, wait: Option<Duration>) -> Result<Option<Json>> {
        self.s.set_read_timeout(wait)?;
        loop {
            if let Some((n, rest)) = self.buf.split_first_chunk::<4>() {
                let n = u32::from_le_bytes(*n) as usize;
                if n > 1 << 24 {
                    return Err(Error::other("not a message"));
                }
                if rest.len() >= n {
                    let m = Json::parse(&String::from_utf8_lossy(&rest[..n])).ok_or(Error::other("not JSON"))?;
                    self.buf.drain(..4 + n);
                    return Ok(Some(m));
                }
            }
            let mut b = [0u8; 4096];
            match self.s.read(&mut b) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.buf.extend_from_slice(&b[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return Ok(None),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
    fn ask(&mut self, args: &[&str]) -> Result<String> {
        self.send(args)?;
        let m = self.next(Some(Duration::from_secs(5)))?.ok_or(ErrorKind::TimedOut)?;
        if m.get("exitCode").and_then(Json::num) == Some(0.0) { Ok(m.text("stdout").unwrap_or_default()) } else { Err(Error::other(m.text("stderr").unwrap_or_default())) }
    }
    fn state(&mut self) -> Result<State> {
        let all = self.ask(&["list-workspaces", "--all", "--format", "%{workspace}|%{monitor-appkit-nsscreen-screens-id}|%{workspace-is-visible}|%{workspace-is-focused}"])?;
        let used = self.ask(&["list-workspaces", "--monitor", "all", "--empty", "no"])?;
        // One that does not know modes says so. Without an answer, a late one would be taken for that to the next question.
        let mode = match self.ask(&["list-modes", "--current"]) {
            Err(e) if e.kind() != ErrorKind::Other => return Err(e),
            m => m.unwrap_or_default().trim().to_string(),
        };
        let mut st = State { mode, ..State::default() };
        for l in all.lines() {
            // From the right, in case a name has a bar in it.
            let mut p = l.rsplitn(4, '|');
            let (Some(focused), Some(visible), Some(nth), Some(name)) = (p.next(), p.next(), p.next(), p.next()) else { continue };
            if focused == "true" {
                st.focused = name.into();
            }
            st.spaces.push(Space { name: name.into(), monitor: nth.parse().map_or(Monitor::Unknown, Monitor::Nth), visible: visible == "true", occupied: used.lines().any(|u| u == name) });
        }
        Ok(st)
    }
}

/// The contents of a `workspaces-changed` event.
fn everything(m: &Json) -> State {
    let space = |w: &Json| {
        let monitor = w.get("monitor").and_then(Json::num).map_or(Monitor::Unknown, |n| Monitor::Id(n as u32));
        Some(Space { name: w.text("workspace")?, monitor, visible: w.is("visible"), occupied: w.is("occupied") })
    };
    State { spaces: m.get("workspaces").map_or(&[][..], Json::list).iter().filter_map(space).collect(), focused: m.text("focused").unwrap_or_default(), mode: m.text("mode").unwrap_or_default() }
}

/// Keep telling the main thread about workspaces, for as long as Rebar runs.
pub fn start() {
    let work = || {
        let path = socket();
        loop {
            until_gone(&path, &|n| post(Event::Wm(n)), Duration::from_secs(8));
            while Link::open(&path).is_err() {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    };
    std::thread::Builder::new().name("workspaces".into()).stack_size(256 << 10).spawn(work).expect("a thread");
}

/// Follow the window manager until it has been away for longer than `patience`. Going from one to another
/// takes some seconds, in which the bar keeps what it shows.
fn until_gone(path: &str, tell: &dyn Fn(News), patience: Duration) {
    let mut seen = Instant::now();
    loop {
        let heard = Cell::new(false);
        let _ = follow(path, &|n| {
            heard.set(true);
            tell(n);
        });
        if heard.get() {
            seen = Instant::now();
        }
        if seen.elapsed() > patience {
            return tell(News::Gone);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn follow(path: &str, tell: &dyn Fn(News)) -> Result<()> {
    let mut l = Link::open(path)?;
    l.send(&["subscribe", EVERYTHING])?;
    let mut m = l.next(Some(Duration::from_secs(5)))?.ok_or(ErrorKind::TimedOut)?;
    if m.text("_event").as_deref() == Some(EVERYTHING) {
        loop {
            tell(News::State(everything(&m)));
            m = l.next(None)?.ok_or(ErrorKind::TimedOut)?;
        }
    }
    let mut ask = Link::open(path)?;
    let mut events = Link::open(path)?;
    drop(l);
    tell(News::State(ask.state()?));
    events.send(&EVENTS)?;
    // A window that closes on another workspace is not reported, hence the slow second look.
    let (mut wait, quiet) = (Duration::from_secs(30), Duration::from_millis(15));
    loop {
        match events.next(Some(wait))? {
            Some(m) => {
                match m.text("_event").as_deref() {
                    Some("focused-workspace-changed") => tell(News::Focus(m.text("workspace").unwrap_or_default())),
                    Some("mode-changed") => tell(News::Mode(m.text("mode").unwrap_or_default())),
                    Some(_) => {}
                    // The answer to a command: this window manager does not know "subscribe".
                    None => break,
                }
                wait = quiet; // Look up the rest once the burst is over.
            }
            None => {
                wait = Duration::from_secs(30);
                tell(News::State(ask.state()?));
            }
        }
    }
    drop(events);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        tell(News::State(ask.state()?));
    }
}

/// Have the window manager carry out a command, without waiting for it.
pub fn run(args: Vec<String>) {
    std::thread::spawn(move || Link::open(&socket())?.ask(&args.iter().map(String::as_str).collect::<Vec<_>>()));
}

/// A display came or went. AeroSpace does not report that, so look again once it has settled.
pub fn displays_changed() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(1500));
        settle(&socket(), &|n| post(Event::Wm(n)))
    });
}

/// AeroSpace makes up a workspace for a display that has none left: the first free number. If that
/// display goes, the windows on it are on a workspace that no key leads to, so they go to the focused
/// one. Tilescape sees to its workspaces itself.
fn settle(path: &str, tell: &dyn Fn(News)) -> Result<()> {
    let mut l = Link::open(path)?;
    l.send(&["subscribe", EVERYTHING])?;
    if l.next(Some(Duration::from_secs(5)))?.is_some_and(|m| m.get("_event").is_some()) {
        return Ok(());
    }
    let mut l = Link::open(path)?;
    let st = l.state()?;
    // Without a clear answer about the keys, nothing is moved.
    let keys = Json::parse(&l.ask(&["config", "--get", "mode", "--json"])?).ok_or(Error::other("not JSON"))?;
    let lost = |s: &&Space| s.occupied && !s.visible && s.name.parse::<u32>().is_ok() && !leads_to(&keys, &s.name);
    for s in st.spaces.iter().filter(lost).filter(|_| !st.focused.is_empty()) {
        for w in l.ask(&["list-windows", "--workspace", &s.name, "--format", "%{window-id}"])?.lines() {
            l.ask(&["move-node-to-workspace", "--window-id", w, &st.focused])?;
        }
    }
    tell(News::State(l.state()?));
    Ok(())
}

/// Whether some key binding goes to a workspace.
fn leads_to(keys: &Json, name: &str) -> bool {
    match keys {
        Json::Str(s) => s.strip_prefix("workspace ").is_some_and(|w| w.split_whitespace().any(|w| w == name)),
        Json::List(l) => l.iter().any(|k| leads_to(k, name)),
        Json::Map(m) => m.iter().any(|k| leads_to(&k.1, name)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Mutex};

    const SHORT: Option<Duration> = Some(Duration::from_millis(5));

    #[test]
    fn messages_that_come_in_parts() {
        let (mut far, s) = UnixStream::pair().unwrap();
        let mut l = Link { s, buf: vec![] };
        far.write_all(&[3, 0, 0]).unwrap();
        assert_eq!(l.next(SHORT).unwrap(), None);
        far.write_all(b"\x00123\x01\0\0\x004").unwrap();
        assert_eq!(l.next(SHORT).unwrap(), Some(Json::Num(123.0)));
        assert_eq!(l.next(SHORT).unwrap(), Some(Json::Num(4.0)));
        drop(far);
        assert!(l.next(SHORT).is_err());
    }

    #[test]
    fn focus_moves_ahead() {
        let sp = |name: &str, m, visible| Space { name: name.into(), monitor: Monitor::Id(m), visible, occupied: false };
        let mut s = State { spaces: vec![sp("1", 1, true), sp("Q", 3, true), sp("R", 3, false)], focused: "Q".into(), mode: "main".into() };
        s.focus("R");
        assert_eq!(s.spaces.iter().map(|s| s.visible).collect::<Vec<_>>(), [true, false, true]);
        let on = |s: &State, d| s.on(d).map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!((on(&s, 1), on(&s, 3)), (vec!["1".to_string()], vec!["R".to_string()]), "empty, but on show");
        assert!(s.focus_on(3) && !s.focus_on(1));
        s.focus("5");
        assert_eq!((s.spaces[1].name.as_str(), s.focused.as_str()), ("5", "5"));
    }

    /// A window manager made of canned answers. It hangs up after the last event.
    fn fake(name: &str, subscribe: &'static [(&'static str, &'static [&'static str])], windows: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
        let path = std::env::temp_dir().join(format!("rebar-{}-{name}.sock", std::process::id())).to_string_lossy().into_owned();
        let _ = std::fs::remove_file(&path);
        let (l, heard) = (UnixListener::bind(&path).unwrap(), Arc::new(Mutex::new(vec![])));
        let log = heard.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let log = log.clone();
                std::thread::spawn(move || -> Option<()> {
                    let mut l = Link { s, buf: vec![] };
                    let mut v = [0; 4];
                    l.s.read_exact(&mut v).ok()?;
                    l.s.write_all(&v).ok()?;
                    let say = |l: &mut Link, j: &str| l.s.write_all(&[&(j.len() as u32).to_le_bytes(), j.as_bytes()].concat()).ok();
                    loop {
                        let m = l.next(None).ok()??;
                        let args: Vec<&str> = m.get("args")?.list().iter().filter_map(Json::str).collect();
                        let ok = |out: &str| format!(r#"{{"exitCode":0,"stderr":"","stdout":{}}}"#, quote(out));
                        let answer = match args[..] {
                            ["subscribe", first, ..] => match subscribe.iter().find(|s| s.0 == first) {
                                Some((_, events)) => {
                                    for e in *events {
                                        say(&mut l, e)?;
                                        std::thread::sleep(Duration::from_millis(40));
                                    }
                                    return None;
                                }
                                None => r#"{"exitCode":1,"stdout":"","stderr":"unknown event"}"#.into(),
                            },
                            ["list-workspaces", "--all", ..] => ok("9|2|true|false\n10|1|false|false\nQ|1|true|true\nR|1|false|false"),
                            ["list-workspaces", ..] => ok(windows),
                            ["list-modes", ..] if windows.contains("no modes") => r#"{"exitCode":2,"stdout":"","stderr":"what?"}"#.into(),
                            ["list-modes", ..] if windows.contains("hangs up") => return None,
                            ["list-modes", ..] => ok("main"),
                            ["list-windows", ..] => ok("41\n42"),
                            ["config", ..] => ok(if windows.contains("bound") { r#"{"main":{"binding":{"alt-0":["workspace 10","mode main"]}}}"# } else { r#"{"main":{"binding":{"alt-1":"workspace 1","alt-0":"move-node-to-workspace 10"}}}"# }),
                            _ => ok(""),
                        };
                        log.lock().unwrap().push(args.join(" "));
                        say(&mut l, &answer)?;
                    }
                });
            }
        });
        (path, heard)
    }
    fn told(path: &str, f: fn(&str, &dyn Fn(News)) -> Result<()>) -> Vec<News> {
        let all = Mutex::new(vec![]);
        let _ = f(path, &|n| all.lock().unwrap().push(n));
        let _ = std::fs::remove_file(path);
        all.into_inner().unwrap()
    }

    #[test]
    fn tilescape_needs_no_questions() {
        const ONE: &str = r#"{"_event":"workspaces-changed","mode":"main","focused":"Q","workspaces":[{"workspace":"9","monitor":1,"visible":true,"occupied":false},{"workspace":"Q","monitor":3,"visible":true,"occupied":true}]}"#;
        const TWO: &str = r#"{"_event":"workspaces-changed","mode":"resize","focused":"9","workspaces":[{"workspace":"9","monitor":1,"visible":true,"occupied":false}]}"#;
        let (path, heard) = fake("full", &[(EVERYTHING, &[ONE, TWO])], "");
        let news = told(&path, follow);
        let [News::State(a), News::State(b)] = &news[..] else { panic!("{news:?}") };
        assert_eq!(a.spaces[1], Space { name: "Q".into(), monitor: Monitor::Id(3), visible: true, occupied: true });
        assert_eq!((a.focused.as_str(), b.mode.as_str(), b.on(1).count(), a.on(3).count(), a.on(7).count()), ("Q", "resize", 1, 1, 0));
        assert!(heard.lock().unwrap().is_empty());
    }

    #[test]
    fn a_pause_does_not_clear_the_bar() {
        // It hangs up after each event, and also says something this version does not know.
        const ONE: &str = r#"{"_event":"workspaces-changed","new":{"a":[1]},"mode":"main","focused":"Q","workspaces":[{"workspace":"Q","monitor":77,"visible":true,"occupied":true,"more":null}]}"#;
        let (path, _) = fake("pause", &[(EVERYTHING, &[ONE])], "");
        let p = path.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            let _ = std::fs::remove_file(p);
        });
        let news = told(&path, |p, tell| {
            until_gone(p, tell, Duration::from_millis(400));
            Ok(())
        });
        let (last, before) = news.split_last().unwrap();
        assert!(*last == News::Gone && before.len() >= 2 && before.iter().all(|n| matches!(n, News::State(s) if s.on(77).count() == 1)), "{news:?}");
    }

    #[test]
    fn aerospace_is_asked_after_its_events() {
        const FOCUS: &str = r#"{"_event":"focused-workspace-changed","prevWorkspace":"Q","workspace":"R"}"#;
        let (path, _) = fake("events", &[("focused-workspace-changed", &[FOCUS])], "Q\nR");
        let news = told(&path, follow);
        let [News::State(a), News::Focus(f), News::State(_)] = &news[..] else { panic!("{news:?}") };
        assert_eq!((a.focused.as_str(), a.mode.as_str(), f.as_str()), ("Q", "main", "R"));
        assert_eq!(a.spaces[0], Space { name: "9".into(), monitor: Monitor::Nth(2), visible: true, occupied: false });
        assert_eq!(a.on(0).map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Q", "R"]);
    }

    #[test]
    fn no_answer_is_not_no_mode() {
        let ask = |name, windows| {
            let (path, _) = fake(name, &[], windows);
            let st = Link::open(&path).unwrap().state();
            let _ = std::fs::remove_file(path);
            st
        };
        assert!(ask("old", "Q\nno modes").is_ok_and(|s| s.mode.is_empty() && s.focused == "Q"));
        assert!(ask("silent", "Q\nhangs up").is_err());
    }

    #[test]
    fn windows_come_back_from_a_lost_display() {
        let (path, heard) = fake("lost", &[], "10\nQ\nR");
        assert!(matches!(told(&path, settle)[..], [News::State(_)]));
        let moved: Vec<String> = heard.lock().unwrap().iter().filter(|c| c.starts_with("move")).cloned().collect();
        assert_eq!(moved, ["move-node-to-workspace --window-id 41 Q", "move-node-to-workspace --window-id 42 Q"]);
        let (path, heard) = fake("kept", &[], "Q\nR");
        told(&path, settle);
        assert!(!heard.lock().unwrap().iter().any(|c| c.starts_with("move")));
        let (path, heard) = fake("keys", &[], "10\nQ\nbound");
        told(&path, settle);
        assert!(!heard.lock().unwrap().iter().any(|c| c.starts_with("move")), "a key leads there");
        let (path, heard) = fake("own", &[(EVERYTHING, &[r#"{"_event":"workspaces-changed"}"#])], "10");
        assert!(told(&path, settle).is_empty() && heard.lock().unwrap().is_empty(), "Tilescape is left alone");
    }
}
