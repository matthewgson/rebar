//! `film REBAR DIR`: record the README's demo. Plays a script on a hidden Rebar with made-up data and
//! photographs its windows over a drawn landscape, with a drawn pointer. Nothing of this Mac is in the
//! pictures, and its pointer and keyboard are left alone. Writes DIR/MILLISECONDS.png whenever the
//! picture has changed. `scripts/demo.sh` makes the film out of them.
#![allow(dead_code, unused_imports, unused_macros)]

#[path = "../src/ffi.rs"]
mod ffi;

use ffi::{Canvas, Cf, Id, Line, NIL, Rect, cfstr, font};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// The part of the screen in the picture, in points, and pixels per point.
const W: f64 = 1120.0;
const H: f64 = 448.0;
const SCALE: f64 = 1.6;
const PX: (usize, usize) = ((W * SCALE) as usize, (H * SCALE) as usize);
/// How far down the bar reaches.
const BAR: f64 = 40.0;
/// The first and last caption.
const NAME: (&str, &str) = ("Rebar", "A status bar for macOS, in Rust");
/// Where the pointer starts and ends.
const REST: (f64, f64) = (430.0, 210.0);

#[derive(Clone, Default)]
struct Stage {
    pointer: (f64, f64),
    pressed: bool,
    caption: (String, String),
    over: bool,
}

/// Plays the script.
struct Actor {
    rebar: PathBuf,
    socket: PathBuf,
    stage: Arc<Mutex<Stage>>,
}

impl Actor {
    fn ask(&self, args: &[&str]) -> Result<String, String> {
        let go = || -> std::io::Result<Vec<u8>> {
            let mut s = UnixStream::connect(&self.socket)?;
            s.write_all(args.join("\0").as_bytes())?;
            s.shutdown(std::net::Shutdown::Write)?;
            let mut answer = vec![];
            s.read_to_end(&mut answer)?;
            Ok(answer)
        };
        let answer = go().map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(answer.get(1..).unwrap_or_default()).into_owned();
        if answer.first() == Some(&0) { Ok(text) } else { Err(text) }
    }
    fn say(&self, title: &str, words: &str) {
        self.stage.lock().unwrap().caption = (title.into(), words.into());
    }
    fn wait(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    fn pointer(&self) -> (f64, f64) {
        self.stage.lock().unwrap().pointer
    }
    fn point(&self, act: &str, x: f64, y: f64) {
        self.stage.lock().unwrap().pointer = (x, y);
        self.ask(&["pointer", act, &x.to_string(), &y.to_string()]).expect("Rebar takes the pointer");
    }
    fn glide(&self, act: &str, to: (f64, f64), ms: u64) {
        let (from, start) = (self.pointer(), Instant::now());
        // On its way sideways along the bar, the pointer would open other menus: down first, up last.
        let late = match (from.1 < BAR, to.1 < BAR) {
            (true, false) => (0.4, 1.0),
            (false, true) => (0.0, 0.6),
            _ => (0.0, 1.0),
        };
        loop {
            let t = (start.elapsed().as_secs_f64() * 1e3 / ms as f64).min(1.0);
            let ease = |t: f64| t * t * (3.0 - 2.0 * t);
            self.point(act, from.0 + (to.0 - from.0) * ease(((t - late.0) / (late.1 - late.0)).clamp(0.0, 1.0)), from.1 + (to.1 - from.1) * ease(t));
            if t >= 1.0 {
                return;
            }
            self.wait(12);
        }
    }
    fn go(&self, what: &str, ms: u64) {
        let at = self.ask(&["find", what]).unwrap_or_else(|e| panic!("{what}: {e}"));
        let (x, y) = at.split_once(' ').expect("two numbers");
        self.glide("move", (x.parse().unwrap(), y.parse().unwrap()), ms);
    }
    fn press(&self, down: bool) {
        let p = self.pointer();
        self.stage.lock().unwrap().pressed = down;
        self.point(if down { "down" } else { "up" }, p.0, p.1);
    }
    fn click(&self) {
        self.press(true);
        self.wait(110);
        self.press(false);
    }
    fn theme(&self, name: &str) {
        assert!(Command::new(&self.rebar).args(["theme", name]).status().expect("rebar runs").success());
    }

    fn play(&self) {
        self.say(NAME.0, NAME.1);
        self.wait(1100);
        self.say("Workspaces", "Follows Tilescape or AeroSpace");
        for (w, ms) in [("2", 650), ("3", 260), ("1", 380)] {
            self.go(w, ms);
            self.click();
            self.wait(480);
        }
        self.say("Wi-Fi", "See and join the networks around you");
        self.go("wifi", 800);
        self.wait(80);
        self.click();
        self.wait(700);
        self.go("Cafe Guest", 600);
        self.wait(180);
        self.click();
        self.wait(900);
        self.say("Bluetooth", "Connect devices, check their batteries");
        self.go("bluetooth", 550);
        self.wait(600);
        self.go("Living Room Speaker", 500);
        self.wait(150);
        self.click();
        self.wait(850);
        self.say("Sound", "Volume, outputs and microphones");
        self.go("sound", 500);
        self.wait(350);
        self.go("slider", 450);
        self.press(true);
        let (x, y) = self.pointer();
        self.glide("drag", (x - 90.0, y), 420);
        self.glide("drag", (x + 45.0, y), 480);
        self.press(false);
        self.wait(200);
        self.go("MacBook Pro Speakers", 350);
        self.click();
        self.wait(650);
        self.say("Processor", "What is busy right now");
        self.go("cpu", 550);
        self.wait(1200);
        self.say("Calendar", "One click on the clock");
        self.go("clock", 700);
        self.wait(700);
        self.go("month", 350);
        self.click();
        self.wait(650);
        self.go("clock", 350);
        for name in ["tokyo-night", "gruvbox-material", "rose-pine", "nord", "catppuccin-mocha"] {
            self.say("Themes", &format!("rebar theme {name}"));
            self.theme(name);
            self.wait(40);
            self.click();
            self.wait(620);
        }
        self.click();
        self.say(NAME.0, NAME.1);
        self.glide("move", REST, 700);
        self.wait(300);
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (rebar, out) = (PathBuf::from(&a[0]), PathBuf::from(&a[1]));
    let home = PathBuf::from(std::env::var("REBAR_DIR").expect("REBAR_DIR names a folder of its own"));
    let stage = Arc::new(Mutex::new(Stage { pointer: REST, caption: (NAME.0.into(), NAME.1.into()), ..Stage::default() }));
    let actor = Actor { rebar: rebar.clone(), socket: home.join("rebar.sock"), stage: stage.clone() };
    let mut daemon = Command::new(&rebar).arg("daemon").env("REBAR_GHOST", "1").env("REBAR_DEMO", W.to_string()).spawn().expect("rebar starts");
    // A failure ends this program at once, and must not leave the hidden bar behind.
    let (say, bin) = (std::panic::take_hook(), rebar.clone());
    std::panic::set_hook(Box::new(move |p| {
        say(p);
        let _ = Command::new(&bin).arg("quit").status();
    }));
    let ready = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        actor.ask(&["status"]).is_ok()
    });
    assert!(ready, "Rebar did not start");
    std::thread::sleep(Duration::from_millis(400));
    let window = |s: &str, kind: &str| -> Option<usize> { s.lines().find(|l| l.starts_with(kind))?.split_once("window ")?.1.split([' ', ',']).next()?.parse().ok() };
    let bar = window(&actor.ask(&["status"]).unwrap(), "bar:").expect("a bar");
    // The menu's window is made when it is first needed.
    actor.ask(&["menu", "clock"]).unwrap();
    let menu = window(&actor.ask(&["status"]).unwrap(), "menu:").expect("a menu");
    actor.ask(&["menu"]).unwrap();

    let land = landscape();
    // Compressing is slow, so several threads share it.
    let (tx, rx) = mpsc::sync_channel::<(u128, Vec<u8>)>(48);
    let rx = Arc::new(Mutex::new(rx));
    std::thread::scope(|s| {
        for _ in 0..6 {
            let (rx, out) = (rx.clone(), out.clone());
            s.spawn(move || {
                loop {
                    let next = rx.lock().unwrap().recv();
                    let Ok((ms, mut pixels)) = next else { return };
                    save(&out.join(format!("{ms:06}.png")), &mut pixels);
                }
            });
        }
        s.spawn(move || {
            // Also when it fails, or the recording would never end.
            struct End(Arc<Mutex<Stage>>);
            impl Drop for End {
                fn drop(&mut self) {
                    self.0.lock().unwrap().over = true;
                }
            }
            let _end = End(actor.stage.clone());
            actor.play();
        });
        let (start, mut last, mut shots) = (Instant::now(), vec![], 0);
        let mut words: Option<((String, String), Option<Cf>)> = None;
        loop {
            let now = Instant::now();
            let st = stage.lock().unwrap().clone();
            if words.as_ref().is_none_or(|w| w.0 != st.caption) {
                words = Some((st.caption.clone(), caption(&st.caption)));
            }
            let mut pixels = land.clone();
            compose(&mut pixels, photograph(&[bar, menu][..if on_screen(menu) { 2 } else { 1 }]).as_ref(), words.as_ref().and_then(|w| w.1.as_ref()), &st);
            shots += 1;
            if pixels != last {
                last.clone_from(&pixels);
                tx.send((start.elapsed().as_millis(), pixels)).expect("someone saves it");
            }
            if st.over {
                break;
            }
            std::thread::sleep(Duration::from_millis(20).saturating_sub(now.elapsed()));
        }
        drop(tx);
        println!("{shots} pictures in {:.1} s", start.elapsed().as_secs_f64());
    });
    let _ = daemon.kill();
    let _ = daemon.wait();
}

/// The windows as they are on screen now, the first one at the back.
fn photograph(windows: &[usize]) -> Option<Cf> {
    unsafe {
        let list = Cf::own(CFArrayCreate(NIL, windows.as_ptr().cast(), windows.len() as isize, std::ptr::null()))?;
        Cf::own(CGWindowListCreateImageFromArray(Rect::new(0.0, 0.0, W, H), list.id(), 1 << 3))
    }
}

/// A closed menu would be in the picture as well, but empty.
fn on_screen(window: usize) -> bool {
    unsafe {
        let Some(list) = Cf::own(CFArrayCreate(NIL, [window].as_ptr().cast(), 1, std::ptr::null())) else { return false };
        let Some(all) = Cf::own(CGWindowListCreateDescriptionFromArray(list.id())) else { return false };
        ffi::items(all.id()).first().is_some_and(|w| CFDictionaryContainsKey(*w, cfstr("kCGWindowIsOnscreen").id()) != 0)
    }
}

/// Evening hills. Every value is made up here, so the picture belongs to nobody.
fn landscape() -> Vec<u8> {
    let mix = |a: [f64; 3], b: [f64; 3], t: f64| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
    let sky = [[92.0, 108.0, 170.0], [168.0, 134.0, 184.0], [240.0, 172.0, 150.0], [252.0, 210.0, 160.0]];
    // Height of the ridge, how much it moves, how often, where it starts, and its color.
    let hills = [(0.66, 0.050, 2.1, 0.3, [142.0, 104.0, 150.0]), (0.76, 0.045, 3.3, 1.9, [92.0, 74.0, 126.0]), (0.87, 0.040, 2.6, 4.2, [48.0, 44.0, 84.0])];
    let mut p = Vec::with_capacity(PX.0 * PX.1 * 4);
    for j in 0..PX.1 {
        for i in 0..PX.0 {
            let (x, y) = (i as f64 / PX.0 as f64, j as f64 / PX.1 as f64);
            let t = (y / 0.75 * 3.0).min(2.999);
            let mut c = mix(sky[t as usize], sky[t as usize + 1], t.fract());
            let sun = ((x - 0.30) * W / H).hypot(y - 0.58);
            c = mix(c, [255.0, 226.0, 180.0], (0.55 - sun).max(0.0) * 0.7);
            c = mix(c, [255.0, 240.0, 206.0], (0.055 - sun) * PX.1 as f64 + 0.5);
            for (base, height, f, phase, color) in hills {
                let edge = base - height * ((x * f * 3.0 + phase).sin() + 0.5 * (x * f * 7.0 + phase * 2.0).sin());
                c = mix(c, color, (y - edge) * PX.1 as f64 + 0.5);
            }
            p.extend([c[2] as u8, c[1] as u8, c[0] as u8, 255]);
        }
    }
    p
}

fn caption(c: &(String, String)) -> Option<Cf> {
    let family = "JetBrainsMono Nerd Font";
    let canvas = Canvas::new(W, H, SCALE)?;
    canvas.text(&Line::new(&c.0, &font(family, "Bold", 30.0)), 36.0, 62.0, 0xffff_ffff);
    canvas.text(&Line::new(&c.1, &font(family, "Medium", 15.0)), 37.0, 34.0, 0xe6ff_ffff);
    canvas.finish()
}

fn compose(pixels: &mut [u8], windows: Option<&Cf>, caption: Option<&Cf>, s: &Stage) {
    let c = context(pixels);
    unsafe {
        CGContextSetInterpolationQuality(c.id(), 3);
        for i in [caption, windows].into_iter().flatten() {
            CGContextDrawImage(c.id(), Rect::new(0.0, 0.0, PX.0 as f64, PX.1 as f64), i.id());
        }
        // From here on in points, down from the pointer's tip.
        CGContextTranslateCTM(c.id(), s.pointer.0 * SCALE, (H - s.pointer.1) * SCALE);
        CGContextScaleCTM(c.id(), SCALE * 1.15, -SCALE * 1.15);
        if s.pressed {
            CGContextSetRGBFillColor(c.id(), 1.0, 1.0, 1.0, 0.35);
            CGContextFillEllipseInRect(c.id(), Rect::new(-12.0, -12.0, 24.0, 24.0));
        }
        let arrow = [(0.0, 0.0), (0.0, 16.5), (3.9, 12.9), (6.5, 18.9), (9.0, 17.8), (6.4, 11.9), (11.7, 11.9)];
        for fill in [false, true] {
            CGContextMoveToPoint(c.id(), arrow[0].0, arrow[0].1);
            arrow[1..].iter().for_each(|p| CGContextAddLineToPoint(c.id(), p.0, p.1));
            CGContextClosePath(c.id());
            if fill {
                CGContextSetRGBFillColor(c.id(), 0.05, 0.05, 0.07, 1.0);
                CGContextFillPath(c.id());
            } else {
                CGContextSetRGBStrokeColor(c.id(), 1.0, 1.0, 1.0, 1.0);
                CGContextSetLineWidth(c.id(), 2.4);
                CGContextSetLineJoin(c.id(), 1);
                CGContextStrokePath(c.id());
            }
        }
    }
}

fn context(pixels: &mut [u8]) -> Cf {
    unsafe {
        let space = Cf::own(CGColorSpaceCreateDeviceRGB()).expect("a color space");
        Cf::own(CGBitmapContextCreate(pixels.as_mut_ptr(), PX.0, PX.1, 8, PX.0 * 4, space.id(), 2 | 2 << 12)).expect("a picture")
    }
}

fn save(path: &Path, pixels: &mut [u8]) {
    let (path, kind) = (cfstr(&path.to_string_lossy()), cfstr("public.png"));
    let c = context(pixels);
    unsafe {
        let image = Cf::own(CGBitmapContextCreateImage(c.id())).expect("a picture");
        let url = Cf::own(CFURLCreateWithFileSystemPath(NIL, path.id(), 0, 0)).expect("a path");
        let d = Cf::own(CGImageDestinationCreateWithURL(url.id(), kind.id(), 1, NIL)).expect("a file");
        CGImageDestinationAddImage(d.id(), image.id(), NIL);
        assert!(CGImageDestinationFinalize(d.id()) != 0, "the picture was not saved");
    }
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CFArrayCreate(a: Id, values: *const Id, n: isize, calls: *const c_void) -> Id;
    fn CFURLCreateWithFileSystemPath(a: Id, path: Id, style: isize, folder: u8) -> Id;
    fn CGWindowListCreateImageFromArray(r: Rect, windows: Id, options: u32) -> Id;
    fn CGWindowListCreateDescriptionFromArray(windows: Id) -> Id;
    fn CFDictionaryContainsKey(d: Id, key: Id) -> u8;
    fn CGColorSpaceCreateDeviceRGB() -> Id;
    fn CGBitmapContextCreate(data: *mut u8, w: usize, h: usize, bits: usize, row: usize, space: Id, info: u32) -> Id;
    fn CGBitmapContextCreateImage(c: Id) -> Id;
    fn CGContextSetInterpolationQuality(c: Id, q: i32);
    fn CGContextDrawImage(c: Id, r: Rect, i: Id);
    fn CGContextTranslateCTM(c: Id, x: f64, y: f64);
    fn CGContextScaleCTM(c: Id, x: f64, y: f64);
    fn CGContextSetRGBFillColor(c: Id, r: f64, g: f64, b: f64, a: f64);
    fn CGContextSetRGBStrokeColor(c: Id, r: f64, g: f64, b: f64, a: f64);
    fn CGContextFillEllipseInRect(c: Id, r: Rect);
    fn CGContextMoveToPoint(c: Id, x: f64, y: f64);
    fn CGContextAddLineToPoint(c: Id, x: f64, y: f64);
    fn CGContextClosePath(c: Id);
    fn CGContextFillPath(c: Id);
    fn CGContextStrokePath(c: Id);
    fn CGContextSetLineWidth(c: Id, w: f64);
    fn CGContextSetLineJoin(c: Id, j: i32);
    fn CGImageDestinationCreateWithURL(url: Id, kind: Id, n: usize, o: Id) -> Id;
    fn CGImageDestinationAddImage(d: Id, i: Id, o: Id);
    fn CGImageDestinationFinalize(d: Id) -> u8;
}
