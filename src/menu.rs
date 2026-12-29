//! The menus under the bar, made of rows. `menus.rs` says what is in them.

use crate::ffi::{Argb, Canvas, Id, Layer, Point, Rect, animate};
use crate::sys::audio::Side;
use crate::text::{Face, Fonts, Label, Weight::*, Word, word};
use crate::theme::*;
use crate::window::{Field, Screen, Window};

/// What a click does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Run(Vec<String>),
    Open(String),
    Copy(String),
    WifiPower(bool),
    WifiJoin(String),
    AllowLocation,
    BluetoothPower(bool),
    BluetoothLink(String, bool),
    BluetoothSearch(bool),
    BluetoothPair(String),
    BluetoothConfirm(bool),
    AllowBluetooth,
    AllowBanners,
    HideMenuBar,
    Mute(Side, bool),
    Device(Side, u32),
    InputSource(String),
    Month(i32),
    /// Fold the list of themes out or in.
    Themes,
    Theme(&'static str),
}

impl Act {
    /// Whether the menu has done its job after this.
    pub fn closes(&self) -> bool {
        matches!(self, Act::Run(_) | Act::Open(_) | Act::Copy(_) | Act::InputSource(_) | Act::HideMenuBar)
    }
}

pub type Glyph = (&'static str, Argb);

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub icon: Option<Glyph>,
    pub text: String,
    pub color: Argb,
    pub detail: String,
    pub tail: Option<Glyph>,
    pub act: Option<Act>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Head { title: String, detail: String, switch: Option<(bool, Act)> },
    Item(Item),
    Small(String),
    Line,
    Pair(String, String),
    Slider { icon: Glyph, value: f32, side: Side, mute: Act },
    /// Values from 0 to 1, oldest first.
    Plot(Vec<(Vec<f32>, Argb)>),
    Month(String),
    /// Text, color, and whether it is today.
    Days(Vec<(String, Argb, bool)>),
    /// A place to type the password of this network.
    Password(String),
    Note(String, Argb),
}

impl Row {
    fn height(&self) -> f64 {
        match self {
            Row::Head { .. } => 32.0,
            Row::Item(_) => 26.0,
            Row::Small(_) => 24.0,
            Row::Line => 9.0,
            Row::Pair(..) => 21.0,
            Row::Slider { .. } => 30.0,
            Row::Plot(_) => 50.0,
            Row::Month(_) => 32.0,
            Row::Days(_) => 27.0,
            Row::Password(_) => 34.0,
            Row::Note(..) => 20.0,
        }
    }
    fn responds(&self) -> bool {
        matches!(self, Row::Item(Item { act: Some(_), .. }) | Row::Slider { .. } | Row::Head { switch: Some(_), .. })
    }
}

/// From the menu's edge to a row's highlight, and from there to its text.
const INSET: f64 = 5.0;
const PAD: f64 = 12.0;
const START: f64 = INSET + PAD;
const ICON: f64 = 24.0;
/// A highlighted row's text moves this far.
const SLIDE: f64 = 4.0;
const EDGE: f64 = 6.0;
const TEXT: Face = Face(Medium, 13);
const DETAIL: Face = Face(Medium, 12);
const TITLE: Face = Face(Bold, 13);
const SMALL: Face = Face(Bold, 11);
const SWITCH: Rect = Rect::new(0.0, 7.0, 32.0, 18.0);
/// The track of a slider, from the menu's left edge to its right.
const TRACK: (f64, f64) = (START + ICON + 2.0, START);

#[derive(Default)]
struct View {
    back: Option<Layer>,
    layers: Vec<Layer>,
    /// Label, x, and whether it slides when the row lights up.
    labels: Vec<(Label, f64, bool)>,
}

impl View {
    fn remove(self) {
        self.back.iter().chain(&self.layers).for_each(Layer::remove);
        self.labels.iter().for_each(|l| l.0.layer.remove());
    }
}

pub struct Menu {
    pub window: Window,
    content: Layer,
    pub open: bool,
    rows: Vec<Row>,
    views: Vec<View>,
    tops: Vec<f64>,
    /// Width, visible height, and how far the content is scrolled.
    size: (f64, f64),
    scroll: f64,
    hover: Option<usize>,
    pub field: Option<(String, Field)>,
    theme: Theme,
    scale: f64,
    /// Left end, top, and right end of the space it may take, in AppKit's coordinates, and
    /// whether it hangs from its right end.
    hang: (f64, f64, bool),
    max_height: f64,
    observer: usize,
}

impl Menu {
    pub fn new(observer: Id) -> Menu {
        let window = Window::new(Rect::new(0.0, 0.0, 300.0, 100.0), true);
        window.root.radius(10.0);
        window.root.clip();
        let content = Layer::new();
        window.root.add(&content);
        Menu {
            window,
            content,
            open: false,
            rows: vec![],
            views: vec![],
            tops: vec![],
            size: (0.0, 0.0),
            scroll: 0.0,
            hover: None,
            field: None,
            theme: Theme::default(),
            scale: 2.0,
            hang: (0.0, 0.0, false),
            max_height: 1000.0,
            observer: observer as usize,
        }
    }

    /// Open under an item that spans `span` of the screen.
    pub fn show(&mut self, rows: Vec<Row>, width: f64, span: (f64, f64), screen: &Screen, fonts: &mut Fonts, theme: Theme) {
        self.hide();
        let f = screen.frame;
        self.theme = theme;
        self.scale = screen.scale;
        self.max_height = f.h - TOP - BAR - 60.0;
        let from_right = (span.0 + span.1) / 2.0 > f.w / 2.0;
        let x = if from_right { span.1.min(f.w - MARGIN) } else { (span.0 - 3.0).max(MARGIN) };
        self.hang = (f.x + x, f.y + f.h - (BAR + 6.0), from_right);
        self.scroll = 0.0;
        self.open = true;
        animate(0.0, || {
            self.dress();
            self.update(rows, width, fonts, theme);
            // Start a little higher and drop into place.
            self.content.frame(Rect::new(0.0, -5.0, self.size.0, 1.0));
        });
        self.window.show();
        animate(0.14, || self.place_content());
    }
    fn dress(&self) {
        self.window.root.fill(self.theme.bg);
        self.window.root.border(1.0, fade(self.theme.overlay, 0x99));
    }
    pub fn hide(&mut self) {
        if self.open {
            self.open = false;
            self.field = None;
            self.window.hide();
            self.hover = None;
            self.rows.clear();
            self.tops.clear();
            // At once: left to itself, the old text fades out over the next menu.
            animate(0.0, || self.views.drain(..).for_each(View::remove));
        }
    }

    /// Show other rows, redrawing those that differ.
    pub fn update(&mut self, rows: Vec<Row>, width: f64, fonts: &mut Fonts, theme: Theme) {
        let repaint = self.theme != theme;
        if !self.open || !repaint && rows == self.rows && width == self.size.0 {
            return;
        }
        self.theme = theme;
        let total = rows.iter().map(Row::height).sum::<f64>() + 2.0 * EDGE;
        let size = (width, total.min(self.max_height));
        let resized = size != self.size;
        let keep = |i: usize| !resized || i < self.rows.len() && width == self.size.0;
        // A switch that flips is the one change that moves; the rest is simply there.
        let flips = |i: usize| matches!((self.rows.get(i), &rows[i]), (Some(Row::Head { title: a, detail: b, switch: Some(_) }), Row::Head { title: c, detail: d, switch: Some(_) }) if a == c && b == d);
        let fresh: Vec<bool> = (0..rows.len()).map(|i| repaint || !(keep(i) && self.rows.get(i).is_some_and(|r| *r == rows[i]) || flips(i))).collect();
        let flipped: Vec<usize> = (0..rows.len()).filter(|i| flips(*i) && self.rows[*i] != rows[*i]).collect();
        let hovered = self.hover.and_then(|h| self.rows.get(h)).and_then(|r| if let Row::Item(i) = r { i.act.clone() } else { None });
        self.size = size;
        self.rows = rows;
        if resized {
            let (x, top, right) = self.hang;
            self.window.place(Rect::new(if right { x - size.0 } else { x }, top - size.1, size.0, size.1));
        }
        animate(0.0, || {
            if repaint {
                self.dress();
            }
            let mut y = EDGE;
            self.tops.clear();
            let mut old: Vec<Option<View>> = self.views.drain(..).map(Some).collect();
            for (i, fresh) in fresh.iter().enumerate() {
                self.tops.push(y);
                let was = old.get_mut(i).and_then(Option::take);
                let v = match was {
                    Some(v) if !fresh => v,
                    was => {
                        was.into_iter().for_each(View::remove);
                        self.draw(i, y, fonts)
                    }
                };
                self.views.push(v);
                y += self.rows[i].height();
            }
            old.into_iter().flatten().for_each(View::remove);
            self.scroll = self.scroll.min((y + EDGE - self.size.1).max(0.0));
            self.place_content();
        });
        animate(MOVE, || flipped.iter().for_each(|i| self.flip(*i)));
        // A list that grows or shrinks must not move the highlight to another entry.
        self.hover = hovered.and_then(|a| self.rows.iter().position(|r| matches!(r, Row::Item(i) if i.act.as_ref() == Some(&a))));
        if let Some(h) = self.hover {
            animate(0.0, || self.light(h, true));
        }
        self.place_field();
        self.window.reshadow();
    }

    fn place_content(&self) {
        self.content.frame(Rect::new(0.0, -self.scroll, self.size.0, 1.0));
    }
    fn place_field(&mut self) {
        let at = self.rows.iter().position(|r| matches!(r, Row::Password(_)));
        let Some((i, Row::Password(ssid))) = at.map(|i| (i, &self.rows[i])) else {
            self.field = None;
            return;
        };
        let y = self.tops[i] + 9.0 - self.scroll;
        match &self.field {
            Some((s, f)) if s == ssid => f.move_to(&self.window, y, 17.0),
            _ => {
                let frame = Rect::new(START + 8.0, y, self.size.0 - 2.0 * START - 16.0, 17.0);
                self.field = None;
                self.field = Some((ssid.clone(), Field::new(&self.window, frame, self.theme.text, "Password, then Return", self.observer as Id)));
            }
        }
    }

    fn draw(&self, i: usize, y: f64, fonts: &mut Fonts) -> View {
        let (t, w, h) = (self.theme, self.size.0, self.rows[i].height());
        let (middle, right) = (y + h / 2.0, w - START);
        let mut v = View::default();
        let layer = |r: Rect, c: Argb, radius: f64| {
            let l = Layer::new();
            self.content.add(&l);
            l.frame(r);
            l.fill(c);
            l.radius(radius);
            l
        };
        let mut put = |word: &Word, x: f64, max: f64, slides: bool, fonts: &mut Fonts| {
            let mut l = Label::new(&self.content);
            l.set(fonts, Some(word), max.max(8.0), self.scale);
            l.at(x, middle);
            v.labels.push((l, x, slides));
        };
        // Words that end at `x`; gives back where they start.
        let end = |word: &Word, x: f64, fonts: &mut Fonts| x - fonts.extent(word).advance.ceil();
        match &self.rows[i] {
            Row::Head { title, detail, switch } => {
                put(&word(title, TITLE, t.text), START, w, false, fonts);
                if !detail.is_empty() {
                    let d = word(detail, TITLE, t.dim);
                    put(&d, end(&d, right, fonts), w, false, fonts);
                }
                if switch.is_some() {
                    v.layers = vec![layer(Rect::default(), t.overlay, SWITCH.h / 2.0), layer(Rect::default(), t.text, SWITCH.h / 2.0 - 2.0)];
                }
            }
            Row::Item(item) => {
                v.back = Some(layer(Rect::new(INSET, y + 1.0, w - 2.0 * INSET, h - 2.0), fade(t.accent, 0), 6.0));
                let mut from = START;
                if let Some((g, c)) = item.icon {
                    put(&word(g, Face(Bold, 15), c), START, ICON, true, fonts);
                    from += ICON;
                }
                let mut to = right;
                if let Some((g, c)) = item.tail {
                    let g = word(g, Face(Bold, 14), c);
                    to = end(&g, to, fonts);
                    put(&g, to, ICON, false, fonts);
                    to -= 8.0;
                }
                if !item.detail.is_empty() {
                    let d = word(&item.detail, DETAIL, t.dim);
                    to = end(&d, to, fonts);
                    put(&d, to, w, false, fonts);
                    to -= 10.0;
                }
                put(&word(&item.text, TEXT, item.color), from, to - from, true, fonts);
            }
            Row::Small(s) => put(&word(s, SMALL, t.dim), START, w, false, fonts),
            Row::Line => v.layers = vec![layer(Rect::new(START, y + 4.0, w - 2.0 * START, 1.0), fade(t.overlay, 0x99), 0.0)],
            Row::Pair(a, b) => {
                let (a, b) = (word(a, DETAIL, t.dim), word(b, DETAIL, t.text));
                put(&a, START, w, false, fonts);
                let x = end(&b, right, fonts).max(START + fonts.extent(&a).advance + 12.0);
                put(&b, x, right - x + 1.0, false, fonts);
            }
            Row::Slider { icon, value, .. } => {
                put(&word(icon.0, Face(Bold, 15), icon.1), START, ICON, false, fonts);
                let (x, len) = (TRACK.0, w - TRACK.0 - TRACK.1);
                let on = (len * f64::from(*value)).clamp(0.0, len);
                v.layers = vec![
                    layer(Rect::new(x, middle - 3.0, len, 6.0), t.overlay, 3.0),
                    layer(Rect::new(x, middle - 3.0, on, 6.0), icon.1, 3.0),
                    layer(Rect::new(x + on - 7.0, middle - 7.0, 14.0, 14.0), t.text, 7.0),
                ];
            }
            Row::Plot(lines) => {
                let area = Rect::new(START, y + 4.0, w - 2.0 * START, h - 10.0);
                let l = layer(area, fade(t.overlay, 0x40), 6.0);
                l.clip();
                if let Some(c) = Canvas::new(area.w, area.h, self.scale) {
                    for (values, color) in lines {
                        let step = area.w / (values.len().max(2) - 1) as f64;
                        let pts: Vec<Point> = values.iter().enumerate().map(|(i, v)| Point { x: i as f64 * step, y: 1.0 + f64::from(v.clamp(0.0, 1.0)) * (area.h - 3.0) }).collect();
                        c.plot(&pts, *color);
                    }
                    l.picture(c.finish().as_ref());
                }
                v.layers = vec![l];
            }
            Row::Month(title) => {
                put(&word(title, TITLE, t.text), START, w, false, fonts);
                put(&word(icon::LEFT, Face(Bold, 18), t.dim), right - 46.0, ICON, false, fonts);
                put(&word(icon::RIGHT, Face(Bold, 18), t.dim), right - 14.0, ICON, false, fonts);
            }
            Row::Days(cells) => {
                let step = (w - 2.0 * (START - 6.0)) / cells.len() as f64;
                for (n, (s, c, today)) in cells.iter().enumerate() {
                    let center = START - 6.0 + step * (n as f64 + 0.5);
                    if *today {
                        v.layers.push(layer(Rect::new((center - 14.0).round(), y + 2.0, 28.0, h - 4.0), t.accent, 8.0));
                    }
                    let d = word(s, if *today { Face(Bold, 12) } else { DETAIL }, *c);
                    put(&d, (center - fonts.extent(&d).advance / 2.0).round(), step, false, fonts);
                }
            }
            Row::Password(_) => v.layers = vec![layer(Rect::new(START, y + 4.0, w - 2.0 * START, h - 8.0), fade(t.overlay, 0x80), 7.0)],
            Row::Note(s, c) => put(&word(s, DETAIL, *c), START, w - 2.0 * START, false, fonts),
        }
        if let [track, knob] = &v.layers[..]
            && let Row::Head { switch: Some((on, _)), .. } = &self.rows[i]
        {
            self.switch(track, knob, y, *on);
        }
        v
    }
    fn switch(&self, track: &Layer, knob: &Layer, y: f64, on: bool) {
        let x = self.size.0 - START - SWITCH.w;
        track.frame(Rect { x, y: y + SWITCH.y, ..SWITCH });
        track.fill(if on { self.theme.accent } else { self.theme.overlay });
        let d = SWITCH.h - 4.0;
        knob.frame(Rect::new(if on { x + SWITCH.w - d - 2.0 } else { x + 2.0 }, y + SWITCH.y + 2.0, d, d));
        knob.fill(if on { self.theme.bg } else { self.theme.text });
    }
    fn flip(&self, i: usize) {
        if let (Row::Head { switch: Some((on, _)), .. }, [track, knob]) = (&self.rows[i], &self.views[i].layers[..]) {
            self.switch(track, knob, self.tops[i], *on);
        }
    }

    fn light(&self, i: usize, on: bool) {
        let Some(v) = self.views.get(i) else { return };
        if let Some(b) = &v.back {
            b.fill(fade(self.theme.accent, if on { 0x40 } else { 0 }));
        }
        let middle = self.tops[i] + self.rows[i].height() / 2.0;
        for (l, x, slides) in &v.labels {
            if *slides {
                l.at(x + if on { SLIDE } else { 0.0 }, middle);
            }
        }
    }
    fn set_hover(&mut self, to: Option<usize>) {
        if self.hover != to {
            let old = std::mem::replace(&mut self.hover, to);
            old.iter().for_each(|i| animate(LIGHT_DOWN, || self.light(*i, false)));
            to.iter().for_each(|i| animate(LIGHT_UP, || self.light(*i, true)));
        }
    }

    fn row_at(&self, p: Point) -> Option<usize> {
        let y = p.y + self.scroll;
        let i = self.tops.iter().rposition(|t| *t <= y)?;
        // The pointer may still have been on its way when the menu closed: then there are no rows.
        (y < self.tops[i] + self.rows.get(i)?.height() && p.x >= 0.0 && p.x < self.size.0).then_some(i)
    }
    pub fn point(&mut self, p: Option<Point>) {
        let to = p.and_then(|p| self.row_at(p)).filter(|i| matches!(&self.rows[*i], Row::Item(Item { act: Some(_), .. })));
        self.set_hover(to);
    }
    /// Move the highlight with the keyboard.
    pub fn step(&mut self, by: isize) {
        let all: Vec<usize> = (0..self.rows.len()).filter(|i| matches!(&self.rows[*i], Row::Item(Item { act: Some(_), .. }))).collect();
        if all.is_empty() {
            return;
        }
        let now = self.hover.and_then(|h| all.iter().position(|a| *a == h));
        let to = match now {
            Some(n) => (n as isize + by).rem_euclid(all.len() as isize) as usize,
            None if by > 0 => 0,
            None => all.len() - 1,
        };
        self.set_hover(Some(all[to]));
        let (top, bottom) = (self.tops[all[to]] - EDGE, self.tops[all[to]] + self.rows[all[to]].height() + EDGE);
        self.scroll = self.scroll.clamp((bottom - self.size.1).max(0.0), top.max(0.0));
        animate(LIGHT_UP, || self.place_content());
    }
    pub fn scroll(&mut self, dy: f64) {
        let total = self.tops.last().zip(self.rows.last()).map_or(0.0, |(t, r)| t + r.height() + EDGE);
        self.scroll = (self.scroll - dy).clamp(0.0, (total - self.size.1).max(0.0));
        animate(0.0, || self.place_content());
        self.place_field();
    }

    /// What Return does: the highlighted row's action.
    pub fn chosen(&self) -> Option<Act> {
        self.hover.and_then(|h| self.rows.get(h)).and_then(|r| if let Row::Item(i) = r { i.act.clone() } else { None })
    }
    pub fn click(&self, p: Point) -> Option<Act> {
        match &self.rows[self.row_at(p)?] {
            Row::Item(i) => i.act.clone(),
            Row::Head { switch: Some((_, a)), .. } if p.x > self.size.0 - START - SWITCH.w - 10.0 => Some(a.clone()),
            Row::Slider { mute, .. } if p.x < TRACK.0 - 6.0 => Some(mute.clone()),
            Row::Month(_) if p.x > self.size.0 - START - 24.0 => Some(Act::Month(1)),
            Row::Month(_) if p.x > self.size.0 - START - 56.0 => Some(Act::Month(-1)),
            _ => None,
        }
    }
    /// The slider at a point, and the value there.
    pub fn slider(&self, p: Point) -> Option<(Side, f32)> {
        match &self.rows[self.row_at(p)?] {
            Row::Slider { side, .. } if p.x >= TRACK.0 - 6.0 => Some((*side, self.value(p))),
            _ => None,
        }
    }
    pub fn value(&self, p: Point) -> f32 {
        ((p.x - TRACK.0) / (self.size.0 - TRACK.0 - TRACK.1)).clamp(0.0, 1.0) as f32
    }
    /// Blink the highlighted row, as macOS menus do when an entry is chosen.
    pub fn press(&self) {
        if let Some(b) = self.hover.and_then(|h| self.views.get(h)).and_then(|v| v.back.as_ref()) {
            animate(0.05, || b.fill(fade(self.theme.accent, 0xa0)));
        }
    }
    /// For the demo: where to point for the row with this text, or "slider".
    pub fn find(&self, what: &str) -> Option<Point> {
        let i = self.rows.iter().position(|r| match r {
            Row::Item(i) => i.text == what,
            Row::Head { title, .. } => title == what,
            Row::Slider { .. } => what == "slider",
            Row::Month(_) => what == "month",
            _ => false,
        })?;
        let x = match self.rows[i] {
            Row::Item(_) => self.size.0 * 0.36,
            Row::Slider { value, .. } => TRACK.0 + f64::from(value) * (self.size.0 - TRACK.0 - TRACK.1),
            _ => self.size.0 - START - 12.0,
        };
        Some(Point { x, y: self.tops[i] + self.rows[i].height() / 2.0 - self.scroll })
    }
    pub fn responds(&self) -> usize {
        self.rows.iter().filter(|r| r.responds()).count()
    }
}

/// How wide the rows want to be, within reason.
pub fn width(rows: &[Row], least: f64, fonts: &mut Fonts) -> f64 {
    let mut of = |s: &str, f: Face| if s.is_empty() { 0.0 } else { fonts.extent(&word(s, f, 0)).advance + 14.0 };
    let need = |r: &Row| match r {
        Row::Item(i) => of(&i.text, TEXT) + of(&i.detail, DETAIL) + if i.icon.is_some() { ICON } else { 0.0 } + if i.tail.is_some() { ICON } else { 0.0 },
        Row::Pair(a, b) => of(a, DETAIL) + of(b, DETAIL),
        Row::Head { title, detail, .. } => of(title, TITLE) + of(detail, TITLE),
        Row::Note(s, _) => of(s, DETAIL),
        _ => 0.0,
    };
    (rows.iter().map(need).fold(0.0, f64::max) + 2.0 * START).ceil().clamp(least, 380.0)
}
