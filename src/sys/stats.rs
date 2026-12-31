//! Processor, memory and network load, straight from the kernel's counters. This is the one thing
//! that has to be asked for on a timer; an answer takes a few microseconds.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::null_mut;
use std::time::Instant;

unsafe extern "C" {
    fn mach_host_self() -> u32;
    fn host_statistics(h: u32, flavor: i32, out: *mut u32, n: *mut u32) -> i32;
    fn host_statistics64(h: u32, flavor: i32, out: *mut u32, n: *mut u32) -> i32;
    fn sysconf(n: i32) -> i64;
    fn sysctl(name: *const i32, n: u32, old: *mut c_void, old_len: *mut usize, new: *const c_void, new_len: usize) -> i32;
    fn sysctlbyname(n: *const c_char, old: *mut c_void, old_len: *mut usize, new: *const c_void, new_len: usize) -> i32;
    fn if_nametoindex(n: *const c_char) -> u32;
    fn proc_listallpids(buf: *mut i32, n: i32) -> i32;
    fn proc_pidpath(pid: i32, buf: *mut c_char, n: u32) -> i32;
    fn proc_name(pid: i32, buf: *mut c_char, n: u32) -> i32;
    fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buf: *mut u32, n: i32) -> i32;
    fn proc_pid_rusage(pid: i32, flavor: i32, buf: *mut u64) -> i32;
    fn mach_timebase_info(i: *mut [u32; 2]) -> i32;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Load {
    /// Percent of all cores.
    pub cpu: u32,
    /// Percent of memory that is taken, as macOS counts it: active, wired and compressed.
    pub ram: u32,
    /// Bytes per second, down and up. `None` without a connection.
    pub net: Option<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory {
    pub total: f64,
    pub active: f64,
    pub wired: f64,
    pub compressed: f64,
}

pub struct Meter {
    host: u32,
    ticks: [u32; 4],
    bytes: Option<(String, [u64; 2], Instant)>,
}

impl Meter {
    pub fn new() -> Meter {
        let host = unsafe { mach_host_self() };
        let mut m = Meter { host, ticks: [0; 4], bytes: None };
        m.ticks = m.cpu_ticks();
        m
    }
    /// User, system, idle, nice.
    fn cpu_ticks(&self) -> [u32; 4] {
        let (mut t, mut n) = ([0u32; 4], 4);
        unsafe { host_statistics(self.host, 3, t.as_mut_ptr(), &mut n) };
        t
    }
    /// The load since the last call.
    pub fn sample(&mut self, interface: Option<&str>) -> Load {
        let now = self.cpu_ticks();
        let d: Vec<u64> = now.iter().zip(self.ticks).map(|(n, o)| u64::from(n.wrapping_sub(o))).collect();
        self.ticks = now;
        let all: u64 = d.iter().sum::<u64>().max(1);
        let m = self.memory();
        Load {
            // Asked again too soon, the counters are the same: that is no load, not a full one.
            cpu: if d.iter().all(|d| *d == 0) { 0 } else { ((all - d[2]) * 100 / all) as u32 },
            ram: ((m.active + m.wired + m.compressed) * 100.0 / m.total.max(1.0)) as u32,
            net: interface.and_then(|i| self.rate(i)),
        }
    }
    fn rate(&mut self, interface: &str) -> Option<(f64, f64)> {
        let now = (interface.to_string(), counters(interface, 512)?, Instant::now());
        let old = self.bytes.replace(now.clone()).filter(|o| o.0 == now.0);
        let Some(old) = old else { return Some((0.0, 0.0)) };
        let secs = (now.2 - old.2).as_secs_f64().max(0.1);
        let per = |i: usize| growth(old.1[i], now.1[i]) as f64 / secs;
        Some((per(0), per(1)))
    }
    pub fn memory(&self) -> Memory {
        // vm_statistics64 as 32-bit words: free, active, inactive and wired come first, the
        // compressor's pages are word 32.
        let (mut v, mut n) = ([0u32; 38], 38);
        unsafe { host_statistics64(self.host, 4, v.as_mut_ptr(), &mut n) };
        let page = unsafe { sysconf(29) } as f64;
        let (mut total, mut len) = (0u64, 8);
        unsafe { sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut total).cast(), &mut len, null_mut(), 0) };
        let bytes = |i: usize| f64::from(v[i]) * page;
        Memory { total: total as f64, active: bytes(1), wired: bytes(3), compressed: bytes(32) }
    }
}

/// How much a counter has grown. macOS tells ordinary apps only the lower 32 bits, so it wraps around
/// every 4 GB; a drop that this cannot explain is an interface that has come back and started over.
fn growth(old: u64, new: u64) -> u64 {
    let d = (new as u32).wrapping_sub(old as u32);
    if d < 1 << 31 { d.into() } else { 0 }
}

/// Bytes in and out of an interface since it came up, modulo 4 GB. The answer also has every address and
/// multicast group of the interface, some 200 bytes for each IPv6 address, and comes whole or not at all.
fn counters(interface: &str, room: usize) -> Option<[u64; 2]> {
    let index = unsafe { if_nametoindex(CString::new(interface).ok()?.as_ptr()) };
    let name = [4, 17, 0, 0, 6, index as i32]; // NET_RT_IFLIST2 for one interface
    let (mut buf, mut len) = (vec![0u64; room], room * 8);
    if index == 0 || unsafe { sysctl(name.as_ptr(), 6, buf.as_mut_ptr().cast(), &mut len, null_mut(), 0) } != 0 {
        return if index == 0 || room > 1 << 16 { None } else { counters(interface, room * 4) };
    }
    // An if_msghdr2; its if_data64 has the byte counts 96 and 104 bytes into the message.
    let kind = (buf[0] >> 24) as u8;
    (kind == 0x12 && len >= 112).then_some([buf[12], buf[13]])
}

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    pub cpu: f64,
    pub memory: f64,
}

/// Per app: processor time and memory of all its processes together. Only the user's own
/// processes; the kernel does not tell about others.
#[derive(Default)]
pub struct Census {
    last: HashMap<i32, u64>,
    at: Option<Instant>,
}

impl Census {
    pub fn take(&mut self) -> Vec<App> {
        let mut pids = vec![0i32; 4096];
        let n = unsafe { proc_listallpids(pids.as_mut_ptr(), (pids.len() * 4) as i32) }.max(0) as usize;
        let mut base = [1u32; 2];
        unsafe { mach_timebase_info(&mut base) };
        let secs = self.at.replace(Instant::now()).map(|t| t.elapsed().as_secs_f64());
        let mut seen = HashMap::new();
        let mut apps: HashMap<String, App> = HashMap::new();
        for pid in pids.into_iter().take(n) {
            // rusage_info_v2: user and system time are words 2 and 3, the memory footprint word 9.
            let mut u = [0u64; 32];
            if unsafe { proc_pid_rusage(pid, 2, u.as_mut_ptr()) } != 0 {
                continue;
            }
            let time = u[2] + u[3];
            let spent = self.last.get(&pid).map_or(0, |t| time.saturating_sub(*t));
            seen.insert(pid, time);
            let Some(name) = app_name(pid) else { continue };
            let a = apps.entry(name.clone()).or_insert(App { name, cpu: 0.0, memory: 0.0 });
            a.memory += u[9] as f64;
            if let Some(s) = secs {
                a.cpu += spent as f64 * f64::from(base[0]) / f64::from(base[1]) / 1e9 / s.max(0.05) * 100.0;
            }
        }
        self.last = seen;
        apps.into_values().collect()
    }
}

/// The app a process belongs to: helpers count for the outermost .app around them.
fn app_name(pid: i32) -> Option<String> {
    let mut b = [0 as c_char; 4096];
    let text = |b: &[c_char]| unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned();
    if unsafe { proc_pidpath(pid, b.as_mut_ptr(), 4096) } > 0 {
        let p = text(&b);
        let app = p.split('/').find_map(|d| d.strip_suffix(".app"));
        return Some(app.or(p.rsplit('/').next())?.to_string());
    }
    (unsafe { proc_name(pid, b.as_mut_ptr(), 4096) } > 0).then(|| text(&b))
}

/// Whether a program of this name runs, whoever runs it.
pub fn running(names: &[&str]) -> Option<i32> {
    let mut pids = vec![0i32; 4096];
    let n = unsafe { proc_listallpids(pids.as_mut_ptr(), (pids.len() * 4) as i32) }.max(0) as usize;
    // The short form of proc_pidinfo answers for processes of other users too. Words 4 to 7 are the
    // name, cut to 16 bytes.
    let mut b = [0u32; 16];
    pids.into_iter().take(n).find(|p| {
        let ok = unsafe { proc_pidinfo(*p, 13, 0, b.as_mut_ptr(), 64) } == 64;
        let bytes: Vec<u8> = b[4..8].iter().flat_map(|w| w.to_ne_bytes()).take_while(|c| *c != 0).collect();
        ok && names.iter().any(|n| bytes == n.as_bytes())
    })
}

/// "0K", "223K", "1.2M", "12M": never more than four characters below a gigabyte, for which the bar has room.
pub fn rate(b: f64) -> String {
    // By what is left after rounding.
    if b >= 1048576.0 * 9.95 {
        format!("{:.0}M", b / 1048576.0)
    } else if b >= 1024.0 * 999.5 {
        format!("{:.1}M", b / 1048576.0)
    } else {
        format!("{:.0}K", b / 1024.0)
    }
}
pub fn size(b: f64) -> String {
    if b >= 1e9 { format!("{:.1} GB", b / 1073741824.0) } else { format!("{:.0} MB", b / 1048576.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_stay_short() {
        assert_eq!([0.0, 500.0, 228_000.0, 1_300_000.0, 150e6].map(rate), ["0K", "0K", "223K", "1.2M", "143M"]);
        assert_eq!([999.4, 999.6, 1023.6, 9.94 * 1024.0, 9.96 * 1024.0, 99.97 * 1024.0].map(|k| rate(k * 1024.0)), ["999K", "1.0M", "1.0M", "9.9M", "10M", "100M"]);
        assert!((0..100_000).all(|i| rate(f64::from(i) * 1e4).len() <= 4));
    }

    /// The offsets above are for this kernel's structures: compare with what the system tools say.
    #[test]
    fn counters_wrap_around() {
        assert_eq!(growth(100, 350), 250);
        assert_eq!(growth(u64::from(u32::MAX) - 9, 10), 20);
        assert_eq!(growth(9_084_612_503, 9_084_612_504), 1);
        assert_eq!(growth(1_000_000, 0), 0, "started over");
    }

    #[test]
    fn agrees_with_the_system() {
        let mut m = Meter::new();
        let mem = m.memory();
        assert!(mem.wired > 5e8 && mem.active > 5e8 && mem.active + mem.wired + mem.compressed < mem.total, "{mem:?}");
        let out = std::process::Command::new("/usr/bin/vm_stat").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let line = text.lines().find(|l| l.contains("occupied by compressor")).unwrap();
        let pages: f64 = line.rsplit(' ').next().unwrap().trim_end_matches('.').parse().unwrap();
        assert!((pages * 16384.0 - mem.compressed).abs() < 5e8, "{pages} pages, {mem:?}");
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(m.sample(Some("lo0")).cpu <= 100);

        let net = std::process::Command::new("/usr/sbin/netstat").args(["-ibn", "-I", "en0"]).output().unwrap();
        let net = String::from_utf8_lossy(&net.stdout).into_owned();
        let f: Vec<u64> = net.lines().nth(1).unwrap().split_whitespace().filter_map(|w| w.parse().ok()).collect();
        let [rx, tx] = counters("en0", 512).unwrap();
        // Columns after the text ones: Mtu, Ipkts, Ierrs, Ibytes, Opkts, Oerrs, Obytes, Coll.
        assert!(counters("en0", 16).is_some() && counters("lo0", 16).is_some() && counters("rebar0", 16).is_none(), "however long the answer is");
        let near = |a: u64, b: u64| growth(a, b).max(growth(b, a)) < 50_000_000;
        assert!(near(rx, f[f.len() - 5]) && near(tx, f[f.len() - 2]), "{rx} {tx} {net}");
    }

    #[test]
    fn no_time_is_no_load() {
        let mut m = Meter::new();
        let next = |_| {
            let before = m.ticks;
            (m.sample(None).cpu, m.ticks == before)
        };
        // Two readings are the same before long.
        let (cpu, _) = (0..1000).map(next).find(|n| n.1).expect("the same reading twice");
        assert_eq!(cpu, 0);
    }

    #[test]
    fn finds_this_process() {
        let mut c = Census::default();
        assert!(c.take().iter().any(|a| a.memory > 1e5));
        assert!(running(&["launchd"]).is_some() && running(&["no such program"]).is_none());
    }
}
