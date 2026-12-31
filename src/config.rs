//! Settings: `~/.config/rebar/rebar.toml`, or the built-in ones without it.

use crate::look::Name;
use crate::theme::{THEMES, Theme};
use crate::toml::{self, Table, Value};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub const BUILT_IN: &str = include_str!("../config/rebar.toml");

/// Islands from left to right, each with its items.
pub type Islands = Vec<Vec<Name>>;

#[derive(Clone, Debug)]
pub struct Config {
    pub theme: Theme,
    pub font: String,
    pub clock: String,
    /// Keep notification banners below the bar.
    pub banners: bool,
    /// Hide Apple's menu bar when Rebar starts.
    pub hide_menu_bar: bool,
    pub left: Islands,
    pub center: Islands,
    pub right: Islands,
}

pub fn path() -> PathBuf {
    if let Some(p) = std::env::var_os("REBAR_CONFIG") {
        return p.into();
    }
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/rebar/rebar.toml")
}

pub fn load() -> Result<Config, String> {
    match std::fs::read_to_string(path()) {
        Ok(t) => read(&t).map_err(|e| format!("{}: {e}", path().display())),
        Err(e) if e.kind() == ErrorKind::NotFound => read(BUILT_IN),
        Err(e) => Err(format!("{}: {e}", path().display())),
    }
}

/// The built-in settings, with whatever `text` sets instead.
pub fn read(text: &str) -> Result<Config, String> {
    let (ours, theirs) = (toml::parse(BUILT_IN).map_err(|e| format!("built-in settings: {e}"))?, toml::parse(text)?);
    for (k, _) in &theirs.0 {
        if ours.get(k).is_none() && k != "colors" {
            return Err(format!("there is no setting '{k}'"));
        }
    }
    // Whatever follows [layout] belongs to it, so a setting added at the end of the file lands there.
    if let Some(l) = theirs.get("layout") {
        for (k, _) in &l.table().ok_or("'layout' has to be a table")?.0 {
            if !["left", "center", "right"].contains(&k.as_str()) {
                return Err(format!("there is no setting '{k}' in [layout]; it has left, center and right"));
            }
        }
    }
    let get = |k: &str| theirs.get(k).or(ours.get(k)).ok_or(format!("'{k}' is missing"));
    let text = |k: &str| get(k)?.str().map(String::from).ok_or(format!("'{k}' has to be text"));
    let islands = |k: &str| {
        let of = |t: &Table| t.get(k).cloned();
        let v = theirs.get("layout").and_then(Value::table).and_then(of).or(ours.get("layout").and_then(Value::table).and_then(of));
        side(&v.ok_or(format!("layout.{k} is missing"))?).map_err(|e| format!("layout.{k}: {e}"))
    };
    let choice = |k: &str| get(k)?.bool().ok_or(format!("'{k}' has to be true or false"));
    let name = text("theme")?;
    let known = || THEMES.map(|t| t.name).join(", ");
    let mut theme = *THEMES.iter().find(|t| t.name == name).ok_or_else(|| format!("no theme '{name}'; there are {}", known()))?;
    if let Some(c) = theirs.get("colors") {
        recolor(&mut theme, c.table().ok_or("'colors' has to be a table")?)?;
    }
    Ok(Config { theme, font: text("font")?, clock: text("clock")?, banners: choice("banners")?, hide_menu_bar: choice("hide_menu_bar")?, left: islands("left")?, center: islands("center")?, right: islands("right")? })
}

fn side(v: &Value) -> Result<Islands, String> {
    let shape = "write lists of names inside a list, like [['wifi', 'battery'], ['clock']]";
    let one = |v: &Value| {
        let n = v.str().ok_or(shape)?;
        Name::parse(n).ok_or(format!("no item '{n}'; there are {}", Name::ALL.map(|a| a.1).join(", ")))
    };
    v.arr().ok_or(shape)?.iter().map(|i| i.arr().ok_or(shape)?.iter().map(one).collect()).collect()
}

fn recolor(t: &mut Theme, set: &Table) -> Result<(), String> {
    for (k, v) in &set.0 {
        let slot = match k.as_str() {
            "bg" => &mut t.bg,
            "overlay" => &mut t.overlay,
            "text" => &mut t.text,
            "dim" => &mut t.dim,
            "accent" => &mut t.accent,
            "red" => &mut t.red,
            "peach" => &mut t.peach,
            "yellow" => &mut t.yellow,
            "green" => &mut t.green,
            "teal" => &mut t.teal,
            "mauve" => &mut t.mauve,
            "pink" => &mut t.pink,
            _ => return Err(format!("no color '{k}'")),
        };
        let hex = v.str().and_then(|s| s.strip_prefix('#')).filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok());
        *slot = 0xff00_0000 | hex.ok_or(format!("colors.{k}: write it like '#89b4fa'"))?;
    }
    Ok(())
}

/// Put another theme into the settings file, leaving the rest of it alone.
pub fn set_theme(name: &str) -> Result<(), String> {
    put_theme(&path(), name)
}

fn put_theme(p: &Path, name: &str) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", p.display());
    let old = match std::fs::read_to_string(p) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => BUILT_IN.into(),
        // There are settings, though they cannot be read: not to be written over.
        Err(e) => return Err(fail(e)),
    };
    let new = with_theme(&old, &format!("theme = '{name}'"));
    read(&new)?;
    replace(p, &new).map_err(fail)
}

/// The old file stays until the new one is complete, so a full disk does not cost the settings. If the
/// file is a link, as people have who keep their settings elsewhere, what it leads to is replaced.
fn replace(p: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(p.parent().unwrap_or(p))?;
    let p = std::fs::canonicalize(p).unwrap_or(p.into());
    let part = p.with_extension(format!("{}.part", std::process::id()));
    let write = || {
        std::fs::write(&part, text)?;
        if let Ok(m) = std::fs::metadata(&p) {
            std::fs::set_permissions(&part, m.permissions())?;
        }
        std::fs::rename(&part, &p)
    };
    write().inspect_err(|_| drop(std::fs::remove_file(&part)))
}

fn with_theme(old: &str, line: &str) -> String {
    let is = |l: &str| l.trim_start().strip_prefix("theme").is_some_and(|r| r.trim_start().starts_with('='));
    if old.lines().any(is) {
        old.lines().map(|l| if is(l) { line } else { l }).collect::<Vec<_>>().join("\n") + "\n"
    } else {
        format!("{line}\n{old}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_settings_work() {
        let c = read(BUILT_IN).unwrap();
        assert_eq!((c.left.len(), c.center.len(), c.right.len()), (1, 1, 4));
        assert_eq!(c.theme, Theme::default());
        assert!(THEMES.iter().all(|t| BUILT_IN.contains(t.name)));
        assert!(c.banners && !read("banners = false").unwrap().banners);
    }

    #[test]
    fn a_file_needs_only_what_differs() {
        let c = read("theme = 'nord'\n[layout]\nright = [['clock']]\n[colors]\naccent = '#010203'").unwrap();
        assert_eq!((c.theme.bg, c.theme.accent, c.right, c.left.len()), (0xff2e3440, 0xff010203, vec![vec![Name::Clock]], 1));
    }

    #[test]
    fn mistakes_are_named() {
        for (t, says) in [("theme = 'x'", "nord"), ("them = 'nord'", "them"), ("layout.left = ['clock']", "inside a list"), ("layout.left = [['clok']]", "clok"), ("colors.accent = 'blue'", "#89b4fa"), ("banners = 18", "true or false"), ("[layout]\nright = [['clock']]\nbanners = false", "'banners' in [layout]"), ("[layout]\ncentre = []", "centre"), ("layout = 5", "table")] {
            assert!(read(t).unwrap_err().contains(says), "{t}: {}", read(t).unwrap_err());
        }
    }

    #[test]
    fn changes_only_the_theme() {
        assert_eq!(with_theme("# a\n theme= 'x' # b\nfont = 'y'\n", "theme = 'z'"), "# a\ntheme = 'z'\nfont = 'y'\n");
        assert_eq!(with_theme("font = 'y'\n", "theme = 'z'"), "theme = 'z'\nfont = 'y'\n");
    }

    #[test]
    fn the_settings_file_is_not_lost() {
        let d = std::env::temp_dir().join(format!("rebar-settings-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (file, link) = (d.join("real.toml"), d.join("rebar.toml"));
        // Not UTF-8, as an old editor writes it.
        std::fs::write(&file, b"# caf\xe9\nfont = 'Menlo'\n").unwrap();
        assert!(put_theme(&file, "nord").is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"# caf\xe9\nfont = 'Menlo'\n");
        // A link stays one.
        std::fs::write(&file, "font = 'Menlo'\n").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        put_theme(&link, "nord").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "theme = 'nord'\nfont = 'Menlo'\n");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "nothing is left behind");
        // Without a file, the built-in settings are written.
        put_theme(&d.join("new/rebar.toml"), "nord").unwrap();
        assert!(std::fs::read_to_string(d.join("new/rebar.toml")).unwrap().contains("theme = 'nord'\n"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
