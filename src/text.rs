//! Words on layers: measured, drawn once into a picture, and redrawn only when they change.

use crate::ffi::{Argb, Canvas, Cf, Extent, Layer, Line, Rect, animate, family_of, font};
use std::cell::Cell;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Medium,
    Bold,
}

/// A weight and a size in points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Face(pub Weight, pub u8);

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub face: Face,
    pub color: Argb,
}

pub fn word(text: impl Into<String>, face: Face, color: Argb) -> Word {
    Word { text: text.into(), face, color }
}

pub struct Fonts {
    family: String,
    loaded: HashMap<Face, Cf>,
    extents: HashMap<(Face, String), Extent>,
}

const PROBE: Face = Face(Weight::Bold, 13);
/// What to try when the wanted font is missing. Only the last one has no icons.
const OTHERS: [&str; 6] = ["JetBrainsMono Nerd Font", "Hack Nerd Font", "FiraCode Nerd Font", "MesloLGS Nerd Font", "CaskaydiaCove Nerd Font", "Menlo"];

impl Fonts {
    pub fn new(family: &str) -> Fonts {
        let mut f = Fonts { family: family.into(), loaded: HashMap::new(), extents: HashMap::new() };
        if family_of(&f.get(PROBE)) == family {
            return f;
        }
        for other in OTHERS {
            (f.family, f.loaded) = (other.into(), HashMap::new());
            if family_of(&f.get(PROBE)) == other {
                break;
            }
        }
        eprintln!("rebar: the font '{family}' is not installed; using {}. The icons need a Nerd Font: brew install --cask font-jetbrains-mono-nerd-font", f.family);
        f
    }
    fn get(&mut self, face: Face) -> Cf {
        let style = if face.0 == Weight::Bold { "Bold" } else { "Medium" };
        self.loaded.entry(face).or_insert_with(|| font(&self.family, style, f64::from(face.1))).clone()
    }
    pub fn extent(&mut self, w: &Word) -> Extent {
        let key = (w.face, w.text.clone());
        if let Some(e) = self.extents.get(&key) {
            return *e;
        }
        if self.extents.len() > 2000 {
            self.extents.clear();
        }
        let e = Line::new(&w.text, &self.get(w.face)).extent();
        self.extents.insert(key, e);
        e
    }
    /// How wide SketchyBar considers a word: the drawn part, rounded up to a point.
    pub fn width(&mut self, w: &Word) -> f64 {
        if w.text.is_empty() { 0.0 } else { (self.extent(w).ink.w + 1.5).floor() }
    }
}

/// Room around the drawn part, so slanted or tall glyphs are not cut off.
const EDGE: f64 = 2.0;

/// A layer showing one word.
pub struct Label {
    pub layer: Layer,
    shown: Option<(Word, f64, f64)>,
    size: (f64, f64),
    place: Cell<(f64, f64)>,
}

impl Label {
    pub fn new(parent: &Layer) -> Label {
        let layer = Layer::new();
        layer.level(2.0);
        parent.add(&layer);
        Label { layer, shown: None, size: (0.0, 0.0), place: Cell::default() }
    }
    /// Show a word, no wider than `max`. The picture fades over if this happens inside `animate`.
    pub fn set(&mut self, fonts: &mut Fonts, w: Option<&Word>, max: f64, scale: f64) {
        let Some(w) = w.filter(|w| !w.text.is_empty()) else {
            if self.shown.take().is_some() {
                self.layer.picture(None);
            }
            return;
        };
        if self.shown.as_ref().is_some_and(|s| s.0 == *w && s.1 == scale && s.2 == max) {
            return;
        }
        let f = fonts.get(w.face);
        let line = Line::new(&w.text, &f).fit(max, &f);
        let e = line.extent();
        let (width, height) = ((e.ink.x.max(0.0) + e.ink.w).max(e.advance).ceil() + 2.0 * EDGE, 2.0 * (f64::from(w.face.1) * 0.8).ceil() + 2.0 * EDGE);
        // The middle of the picture is the middle of the row; see `at`.
        let picture = Canvas::new(width, height, scale).and_then(|c| {
            c.text(&line, EDGE, height / 2.0 - (e.ascent - e.descent) / 2.0, w.color);
            c.finish()
        });
        let resized = self.size != (width, height);
        self.size = (width, height);
        if resized {
            // Another text takes its size at once and only moves, or it would be stretched on the way.
            let (x, y) = self.place.get();
            animate(0.0, || {
                self.layer.picture(picture.as_ref());
                self.at(x, y);
            });
        } else {
            self.layer.picture(picture.as_ref());
        }
        self.shown = Some((w.clone(), scale, max));
    }
    /// Put the word's start at `x` and its middle at `y`.
    pub fn at(&self, x: f64, y: f64) {
        self.place.set((x, y));
        self.layer.frame(Rect::new(x - EDGE, y - self.size.1 / 2.0, self.size.0, self.size.1));
    }
}
