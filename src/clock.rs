//! Local time and the calendar.

use std::ffi::{CString, c_char, c_void};

#[repr(C)]
#[derive(Clone, Copy)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    day: i32,
    month: i32,
    year: i32,
    weekday: i32,
    yearday: i32,
    dst: i32,
    offset: i64,
    zone: *const c_char,
}

unsafe extern "C" {
    fn time(t: *mut i64) -> i64;
    fn localtime_r(t: *const i64, out: *mut Tm) -> *mut c_void;
    fn strftime(b: *mut c_char, n: usize, f: *const c_char, t: *const Tm) -> usize;
}

fn now() -> Tm {
    let mut t = Tm { sec: 0, min: 0, hour: 0, day: 1, month: 0, year: 70, weekday: 4, yearday: 0, dst: 0, offset: 0, zone: std::ptr::null() };
    unsafe {
        let s = time(std::ptr::null_mut());
        localtime_r(&s, &mut t);
    }
    t
}

pub fn format(f: &str) -> String {
    text(f, now())
}

fn text(f: &str, t: Tm) -> String {
    let mut b = [0u8; 256];
    let Ok(f) = CString::new(f) else { return String::new() };
    let n = unsafe { strftime(b.as_mut_ptr().cast(), b.len(), f.as_ptr(), &t) };
    String::from_utf8_lossy(&b[..n]).into_owned()
}

/// Seconds until the text changes: to the next minute, or the next second if it shows those.
pub fn next(f: &str) -> f64 {
    let part = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| f64::from(d.subsec_nanos()) / 1e9);
    if shows_seconds(f) { 1.0 - part } else { f64::from(60 - now().sec.min(59)) - part }
}

/// Many formats do: %S, %-S, %T, %s, %c, %+ and more. So it is tried out.
fn shows_seconds(f: &str) -> bool {
    let t = now();
    let at = |sec| text(f, Tm { sec, ..t });
    at(1) != at(2)
}

pub struct Month {
    pub title: String,
    /// Weeks from Sunday: day number, whether it belongs to this month, whether it is today.
    pub weeks: Vec<Vec<(u32, bool, bool)>>,
}

/// The month that is `ahead` months from now.
pub fn month(ahead: i32) -> Month {
    let t = now();
    of(t.year + 1900, t.month, t.day as u32, ahead)
}

fn of(year: i32, month: i32, today: u32, ahead: i32) -> Month {
    let n = year * 12 + month + ahead;
    let (y, m) = (n.div_euclid(12), n.rem_euclid(12));
    let days = |n: i32| {
        let (y, m) = (n.div_euclid(12), n.rem_euclid(12));
        let leap = y % 4 == 0 && y % 100 != 0 || y % 400 == 0;
        [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][m as usize]
    };
    // Sakamoto's method for the weekday of the first, Sunday being 0.
    let v = if m < 2 { y - 1 } else { y };
    let first = (v + v / 4 - v / 100 + v / 400 + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][m as usize] + 1).rem_euclid(7);
    let (len, before) = (days(n), days(n - 1));
    let cell = |i: i32| {
        let d = i - first + 1;
        if d < 1 {
            ((before + d) as u32, false, false)
        } else if d > len {
            ((d - len) as u32, false, false)
        } else {
            (d as u32, true, ahead == 0 && d as u32 == today)
        }
    };
    let names = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let cells: Vec<_> = (0..(first + len + 6) / 7 * 7).map(cell).collect();
    Month { title: format!("{} {y}", names[m as usize]), weeks: cells.chunks(7).map(<[_]>::to_vec).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months() {
        // December 2026 starts on a Tuesday and has five weeks.
        let m = of(2026, 11, 23, 0);
        assert_eq!((m.title.as_str(), m.weeks.len(), m.weeks[0][1], m.weeks[0][2]), ("December 2026", 5, (30, false, false), (1, true, false)));
        assert_eq!(m.weeks[3][3], (23, true, true));
        // February 2028 is in a leap year and starts on a Tuesday.
        let f = of(2026, 11, 23, 14);
        assert_eq!((f.title.as_str(), f.weeks[4][2], f.weeks[4][3]), ("February 2028", (29, true, false), (1, false, false)));
        assert_eq!(of(2026, 0, 1, -1).title, "December 2025");
    }

    #[test]
    fn formats() {
        assert_eq!(format("%%").as_str(), "%");
        assert!((0.0..=60.0).contains(&next("%H:%M")) && next("%H:%M:%S") <= 1.0);
        assert!(["%S", "%-S", "%T", "%s", "%c", "%r", "%X", "%+", "%OS"].iter().all(|f| shows_seconds(f)));
        assert!(!["%a %d %b %H:%M", "%I:%M %p", "100%%S", "%R", ""].iter().any(|f| shows_seconds(f)));
    }
}
