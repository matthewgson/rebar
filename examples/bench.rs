//! `bench SECONDS ROUNDS SOCKET NAME=PATTERN...`: what the status bars that are running cost, and how
//! long a change of workspace takes to show. `bench/run.sh` starts them and calls this.
//!
//! Processor time is that of the whole coalition: the bar and every script it has started, also those
//! that have ended, as macOS counts it for its energy reports. Speed is measured from outside, in the
//! bar's own picture, the same way for each.
#![allow(dead_code, unused_imports, unused_macros)]

#[path = "../src/ffi.rs"]
mod ffi;

use ffi::{Cf, Id, NIL, Rect, cfstr};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;
use std::time::{Duration, Instant};

struct Program {
    name: String,
    pid: i32,
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (seconds, rounds, socket) = (a[0].parse::<u64>().unwrap(), a[1].parse::<usize>().unwrap(), &a[2]);
    // Stands in for the window manager: Rebar connects to it.
    let listener = UnixListener::bind(socket).expect("a socket");
    println!("ready");
    let mut link = listener.accept().expect("Rebar connects").0;
    let mut version = [0; 4];
    link.read_exact(&mut version).unwrap();
    link.write_all(&version).unwrap();
    go_to(&mut link, 1);

    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    let programs: Vec<Program> = a[3..]
        .iter()
        .map(|p| {
            let (name, pattern) = p.split_once('=').unwrap();
            let out = Command::new("pgrep").args(["-f", pattern]).output().unwrap().stdout;
            let pid = String::from_utf8_lossy(&out).lines().next().and_then(|l| l.parse().ok()).unwrap_or_else(|| panic!("{name} is not running"));
            Program { name: name.into(), pid }
        })
        .collect();

    let before: Vec<Use> = programs.iter().map(|p| used(p.pid)).collect();
    let start = Instant::now();
    std::thread::sleep(Duration::from_secs(seconds));
    let after: Vec<Use> = programs.iter().map(|p| used(p.pid)).collect();
    let secs = start.elapsed().as_secs_f64();
    println!("{:<28}{:>12}{:>12}{:>14}", "", "processor", "memory", "wakeups");
    for ((p, b), a) in programs.iter().zip(&before).zip(&after) {
        println!("{:<28}{:>10.2} %{:>9.1} MB{:>10.1} / s", p.name, (a.seconds - b.seconds) / secs * 100.0, a.megabytes, (a.wakeups - b.wakeups) as f64 / secs);
    }

    println!("\n{:<28}{:>16}{:>12}{:>16}", "change of workspace", "starts to show", "slowest", "all done");
    for p in &programs {
        let sketchy = p.name.starts_with("SketchyBar");
        if sketchy && !p.name.contains("same") {
            continue;
        }
        let windows = windows(p.pid);
        let (mut first, mut last, mut each) = (vec![], vec![], vec![]);
        for i in 0..rounds {
            let to = [2, 3, 1][i % 3];
            // Not in step with the bar's own timers.
            std::thread::sleep(Duration::from_millis(400 + (i as u64 * 137) % 300));
            let mut seen = picture(&windows);
            let start = Instant::now();
            let (mut changes, mut child, mut looks) = (vec![], None, 0);
            if sketchy {
                let bar = std::env::var("BENCH_BAR").unwrap();
                // As AeroSpace's documentation has it.
                child = Command::new("/bin/bash").args(["-c", &format!("{bar} --trigger aerospace_workspace_change FOCUSED_WORKSPACE={to}")]).spawn().ok();
            } else {
                go_to(&mut link, to);
            }
            while start.elapsed() < Duration::from_millis(600) {
                let now = picture(&windows);
                looks += 1;
                if now != seen {
                    changes.push(start.elapsed().as_secs_f64() * 1e3);
                    seen = now;
                }
            }
            each.push(600.0 / f64::from(looks));
            if let Some(mut c) = child {
                let _ = c.wait();
            }
            // The numbers on the right are outside the picture, so this is the workspaces changing.
            if let (Some(f), Some(l)) = (changes.first(), changes.last()) {
                first.push(*f);
                last.push(*l);
            }
        }
        first.sort_by(f64::total_cmp);
        last.sort_by(f64::total_cmp);
        assert!(!first.is_empty(), "{}: nothing changed in its picture", p.name);
        println!("{:<28}{:>13.1} ms{:>9.1} ms{:>13.1} ms   {} of {rounds} seen, looking every {:.1} ms", p.name, first[first.len() / 2], first[first.len() - 1], last[last.len() / 2], first.len(), each.iter().sum::<f64>() / each.len() as f64);
    }
}

/// Tell Rebar what Tilescape would.
fn go_to(link: &mut UnixStream, n: usize) {
    let all: Vec<String> = (1..10).map(|i| format!(r#"{{"workspace":"{i}","monitor":{},"visible":{},"occupied":true}}"#, unsafe { CGMainDisplayID() }, i == n)).collect();
    let m = format!(r#"{{"_event":"workspaces-changed","mode":"main","focused":"{n}","workspaces":[{}]}}"#, all.join(","));
    link.write_all(&[&(m.len() as u32).to_le_bytes(), m.as_bytes()].concat()).expect("Rebar listens");
}

struct Use {
    seconds: f64,
    wakeups: u64,
    megabytes: f64,
}

fn used(pid: i32) -> Use {
    let (mut ids, mut u, mut base, mut r) = ([0u64; 5], [0u64; 64], [0u32; 2], [0u64; 40]);
    unsafe {
        assert_eq!(proc_pidinfo(pid, 20, 0, ids.as_mut_ptr().cast(), 40), 40, "the coalition of {pid}");
        assert_eq!(coalition_info_resource_usage(ids[0], u.as_mut_ptr().cast(), size_of_val(&u)), 0, "its usage");
        mach_timebase_info(base.as_mut_ptr());
        assert_eq!(proc_pid_rusage(pid, 0, r.as_mut_ptr().cast()), 0, "its memory");
    }
    let seconds = u[3] as f64 * f64::from(base[0]) / f64::from(base[1]) / 1e9;
    // Of `rusage_info_v0`: 16 bytes of UUID, then ri_phys_footprint as the eighth number.
    Use { seconds, wakeups: u[4], megabytes: r[2 + 7] as f64 / 1048576.0 }
}

/// All windows of a program; SketchyBar has one for each item.
fn windows(pid: i32) -> Vec<usize> {
    unsafe {
        let all = Cf::own(CGWindowListCopyWindowInfo(0, 0)).expect("the windows");
        let get = |w: Id, k: &str| ffi::number(CFDictionaryGetValue(w, cfstr(k).id()));
        ffi::items(all.id()).into_iter().filter(|w| get(*w, "kCGWindowOwnerPID") == Some(f64::from(pid))).filter_map(|w| get(w, "kCGWindowNumber")).map(|n| n as usize).collect()
    }
}

/// The left end of the bar, where the workspaces are.
fn picture(windows: &[usize]) -> Vec<u8> {
    let y = std::env::var("BENCH_Y").ok().and_then(|y| y.parse().ok()).unwrap_or(0.0);
    unsafe {
        let list = Cf::own(CFArrayCreate(NIL, windows.as_ptr().cast(), windows.len() as isize, std::ptr::null())).unwrap();
        let area = |y| Rect::new(0.0, y, 260.0, 38.0);
        let shot = |y| Cf::own(CGWindowListCreateImageFromArray(area(y), list.id(), 0));
        let i = shot(if windows.len() > 4 { y } else { 0.0 }).expect("a picture");
        let data = Cf::own(CGDataProviderCopyData(CGImageGetDataProvider(i.id()))).expect("its pixels");
        std::slice::from_raw_parts(CFDataGetBytePtr(data.id()), CFDataGetLength(data.id()) as usize).to_vec()
    }
}

unsafe extern "C" {
    fn proc_pidinfo(pid: i32, what: i32, arg: u64, out: *mut c_void, size: i32) -> i32;
    fn proc_pid_rusage(pid: i32, version: i32, out: *mut c_void) -> i32;
    fn coalition_info_resource_usage(id: u64, out: *mut c_void, size: usize) -> i32;
    fn mach_timebase_info(out: *mut u32) -> i32;
    fn CFArrayCreate(a: Id, values: *const Id, n: isize, calls: *const c_void) -> Id;
    fn CFDictionaryGetValue(d: Id, key: Id) -> Id;
    fn CFDataGetBytePtr(d: Id) -> *const u8;
    fn CFDataGetLength(d: Id) -> isize;
    fn CGMainDisplayID() -> u32;
    fn CGWindowListCopyWindowInfo(options: u32, window: u32) -> Id;
    fn CGWindowListCreateImageFromArray(r: Rect, windows: Id, options: u32) -> Id;
    fn CGImageGetDataProvider(i: Id) -> Id;
    fn CGDataProviderCopyData(p: Id) -> Id;
}
