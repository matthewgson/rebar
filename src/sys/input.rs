//! Keyboard input sources.

use crate::ffi::{Cf, Id, NIL, boolean, items, string};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> Id;
    fn TISCreateInputSourceList(filter: Id, all: u8) -> Id;
    fn TISGetInputSourceProperty(s: Id, key: Id) -> Id;
    fn TISSelectInputSource(s: Id) -> i32;
    static kTISPropertyInputSourceID: Id;
    static kTISPropertyLocalizedName: Id;
    static kTISPropertyInputSourceIsSelectCapable: Id;
    static kTISPropertyInputSourceCategory: Id;
    static kTISCategoryKeyboardInputSource: Id;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    pub id: String,
    pub name: String,
}

fn source(s: Id) -> Option<Source> {
    unsafe {
        Some(Source { id: string(TISGetInputSourceProperty(s, kTISPropertyInputSourceID))?, name: string(TISGetInputSourceProperty(s, kTISPropertyLocalizedName))? })
    }
}

pub fn current() -> Option<Source> {
    Cf::own(unsafe { TISCopyCurrentKeyboardInputSource() }).and_then(|s| source(s.id()))
}

fn each<T>(mut f: impl FnMut(Id, Source) -> Option<T>) -> Vec<T> {
    let Some(all) = Cf::own(unsafe { TISCreateInputSourceList(NIL, 0) }) else { return vec![] };
    let usable = |s: &Id| unsafe {
        boolean(TISGetInputSourceProperty(*s, kTISPropertyInputSourceIsSelectCapable)) == Some(true)
            && string(TISGetInputSourceProperty(*s, kTISPropertyInputSourceCategory)) == string(kTISCategoryKeyboardInputSource)
    };
    items(all.id()).into_iter().filter(usable).filter_map(|s| f(s, source(s)?)).collect()
}

pub fn all() -> Vec<Source> {
    each(|_, s| Some(s))
}

pub fn select(id: &str) {
    each(|raw, s| (s.id == id).then(|| unsafe { TISSelectInputSource(raw) }));
}

/// Two letters for the bar, and whether the source types Latin letters. Latin codes rather than
/// 한 / あ / 中: they share the bar's font and baseline.
pub fn short(id: &str) -> (String, bool) {
    let has = |w: &str| id.contains(w);
    if has("Korean") {
        ("KO".into(), false)
    } else if has("Japanese") || has("Kotoeri") {
        ("JA".into(), false)
    } else if has("Pinyin") || has("SCIM") || has("TCIM") {
        ("ZH".into(), false)
    } else if id.ends_with("keylayout.US") || id.ends_with("keylayout.ABC") {
        ("EN".into(), true)
    } else {
        (id.rsplit('.').next().unwrap_or(id).to_uppercase().chars().take(4).collect(), true)
    }
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn names() {
        assert_eq!(short("com.apple.keylayout.ABC"), ("EN".into(), true));
        assert_eq!(short("com.apple.inputmethod.Korean.2SetKorean"), ("KO".into(), false));
        assert_eq!(short("com.apple.keylayout.Dvorak"), ("DVOR".into(), true));
    }
}
