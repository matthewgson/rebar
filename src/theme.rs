//! Colors, icons and measurements. Everything here comes from the SketchyBar setup that Rebar
//! replaces, down to the point.

use crate::ffi::Argb;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    pub bg: Argb,
    /// Idle pills, borders and separators.
    pub overlay: Argb,
    pub text: Argb,
    pub dim: Argb,
    pub accent: Argb,
    pub red: Argb,
    pub peach: Argb,
    pub yellow: Argb,
    pub green: Argb,
    pub teal: Argb,
    pub mauve: Argb,
    pub pink: Argb,
}

const fn theme(name: &'static str, c: [u32; 12]) -> Theme {
    const fn solid(c: u32) -> Argb {
        0xff00_0000 | c
    }
    let [bg, overlay, text, dim, accent, red, peach, yellow, green, teal, mauve, pink] = c;
    Theme {
        name,
        bg: solid(bg),
        overlay: solid(overlay),
        text: solid(text),
        dim: solid(dim),
        accent: solid(accent),
        red: solid(red),
        peach: solid(peach),
        yellow: solid(yellow),
        green: solid(green),
        teal: solid(teal),
        mauve: solid(mauve),
        pink: solid(pink),
    }
}

pub const THEMES: [Theme; 8] = [
    theme("catppuccin-mocha", [0x1e1e2e, 0x45475a, 0xcdd6f4, 0xa6adc8, 0x89b4fa, 0xf38ba8, 0xfab387, 0xf9e2af, 0xa6e3a1, 0x94e2d5, 0xcba6f7, 0xf5c2e7]),
    theme("tokyo-night", [0x1a1b26, 0x3b4261, 0xc0caf5, 0x9aa5ce, 0x7aa2f7, 0xf7768e, 0xff9e64, 0xe0af68, 0x9ece6a, 0x7dcfff, 0xbb9af7, 0xbb9af7]),
    theme("gruvbox-material", [0x282828, 0x504945, 0xd4be98, 0xa89984, 0x7daea3, 0xea6962, 0xe78a4e, 0xd8a657, 0xa9b665, 0x89b482, 0xd3869b, 0xd3869b]),
    theme("rose-pine", [0x191724, 0x26233a, 0xe0def4, 0x908caa, 0x9ccfd8, 0xeb6f92, 0xebbcba, 0xf6c177, 0x31748f, 0x9ccfd8, 0xc4a7e7, 0xebbcba]),
    theme("nord", [0x2e3440, 0x434c5e, 0xeceff4, 0xd8dee9, 0x88c0d0, 0xbf616a, 0xd08770, 0xebcb8b, 0xa3be8c, 0x8fbcbb, 0xb48ead, 0xb48ead]),
    // The grays of these two are lighter than the originals, which are hard to read on an idle pill.
    theme("dracula", [0x282a36, 0x44475a, 0xf8f8f2, 0xadb5cb, 0xbd93f9, 0xff5555, 0xffb86c, 0xf1fa8c, 0x50fa7b, 0x8be9fd, 0xbd93f9, 0xff79c6]),
    theme("one-dark", [0x282c34, 0x3e4452, 0xabb2bf, 0x9097a3, 0x61afef, 0xe06c75, 0xd19a66, 0xe5c07b, 0x98c379, 0x56b6c2, 0xc678dd, 0xc678dd]),
    theme("kanagawa", [0x1f1f28, 0x363646, 0xdcd7ba, 0xc8c093, 0x7e9cd8, 0xe46876, 0xffa066, 0xe6c384, 0x98bb6c, 0x7aa89f, 0x957fb8, 0xd27e99]),
];

impl Default for Theme {
    fn default() -> Theme {
        THEMES[0]
    }
}

impl Theme {
    /// Its name as people write it: "Tokyo Night".
    pub fn title(&self) -> String {
        let one = |w: &str| w[..1].to_uppercase() + &w[1..];
        self.name.split('-').map(one).collect::<Vec<_>>().join(" ")
    }
}

/// The same color at another opacity, 0 to 255.
pub const fn fade(c: Argb, alpha: u32) -> Argb {
    c & 0x00ff_ffff | alpha << 24
}

// --- Measurements, in points -----------------------------------------------------------------

/// From the top of the screen to the bar, which is `BAR` high with the islands centered in it.
pub const TOP: f64 = 2.0;
pub const BAR: f64 = 30.0;
/// From the sides of the screen to the first and last island.
pub const MARGIN: f64 = 10.0;
pub const ISLAND: f64 = 26.0;
pub const ISLAND_RADIUS: f64 = 11.0;
pub const ISLAND_GAP: f64 = 6.0;
/// The highlight behind an item, inset by 3 from its island on every side, corners included.
pub const CHIP: f64 = 20.0;
pub const CHIP_RADIUS: f64 = 8.0;
/// Workspace pills: radius and side padding, idle and focused.
pub const PILL_RADIUS: [f64; 2] = [6.0, 9.0];
pub const PILL_PAD: [f64; 2] = [9.0, 14.0];

// How long things take to change, in seconds.
pub const MOVE: f64 = 0.15;
pub const LIGHT_UP: f64 = 0.1;
pub const LIGHT_DOWN: f64 = 0.066;

/// Glyphs of Nerd Fonts, mostly from its Material Design set.
pub mod icon {
    pub const APPLE: &str = "\u{f179}";
    pub const CPU: &str = "\u{f0ee0}";
    pub const RAM: &str = "\u{f035b}";
    pub const DOWN: &str = "\u{f01da}";
    pub const UP: &str = "\u{f0552}";
    pub const WIFI: &str = "\u{f05a9}";
    pub const WIFI_OFF: &str = "\u{f05aa}";
    /// No bars to four bars.
    pub const BARS: [&str; 5] = ["\u{f092f}", "\u{f091f}", "\u{f0922}", "\u{f0925}", "\u{f0928}"];
    pub const VOLUME: [&str; 3] = ["\u{f057f}", "\u{f0580}", "\u{f057e}"];
    pub const MUTE: &str = "\u{f0581}";
    /// 0, 25, 50, 75 and 100 percent.
    pub const BATTERY: [&str; 5] = ["\u{f008e}", "\u{f007b}", "\u{f007e}", "\u{f0081}", "\u{f0079}"];
    pub const CHARGING: &str = "\u{f0084}";
    pub const CALENDAR: &str = "\u{f00ed}";
    pub const MUSIC: &str = "\u{f075a}";
    pub const BLUETOOTH: &str = "\u{f00af}";
    pub const BLUETOOTH_ON: &str = "\u{f00b1}";
    pub const BLUETOOTH_OFF: &str = "\u{f00b2}";
    pub const KEYBOARD: &str = "\u{f030c}";
    pub const VPN: &str = "\u{f099d}";
    pub const MODE: &str = "\u{f0fb0}";
    pub const ONEDRIVE: &str = "\u{f03ca}";
    pub const GDRIVE: &str = "\u{f02b6}";
    pub const DROPBOX: &str = "\u{f01e3}";
    pub const LOCK: &str = "\u{f033e}";
    pub const CHECK: &str = "\u{f012c}";
    pub const LEFT: &str = "\u{f0141}";
    pub const RIGHT: &str = "\u{f0142}";
    pub const UNFOLDED: &str = "\u{f0140}";
    pub const DOT: &str = "\u{f0765}";
    pub const HEADPHONES: &str = "\u{f02cb}";
    pub const SPEAKER: &str = "\u{f04c3}";
    pub const MOUSE: &str = "\u{f037d}";
    pub const TRACKPAD: &str = "\u{f07f8}";
    pub const GAMEPAD: &str = "\u{f0297}";
    pub const PHONE: &str = "\u{f011c}";
    pub const LAPTOP: &str = "\u{f0322}";
    pub const WATCH: &str = "\u{f0589}";
    pub const DISPLAY: &str = "\u{f0379}";
    pub const MICROPHONE: &str = "\u{f036c}";
    pub const MICROPHONE_OFF: &str = "\u{f036d}";
    pub const CAST: &str = "\u{f0118}";
    pub const USB: &str = "\u{f0553}";
}
