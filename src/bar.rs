//! One screen's bar: keeps layers in step with a layout. Only what differs is touched.

use crate::ffi::{Layer, Point, Rect, animate};
use crate::look::{Island, Part, Placed};
use crate::text::{Fonts, Label};
use crate::theme::*;
use crate::window::{Screen, Window};
use std::collections::HashMap;

struct Item {
    /// The pill of a workspace, or the highlight of anything else.
    back: Layer,
    icon: Label,
    label: Label,
    placed: Option<Placed>,
}

pub struct Bar {
    pub window: Window,
    pub screen: Screen,
    islands: Vec<(Layer, Layer, Option<Rect>)>,
    items: HashMap<Part, Item>,
    theme: Theme,
    hover: Option<Part>,
    /// The item whose menu is open: it stays lit.
    open: Option<Part>,
    /// A full-screen app has the display.
    pub hidden: bool,
}

impl Bar {
    fn frame(s: &Screen) -> Rect {
        let (f, height) = (s.frame, TOP + BAR);
        Rect::new(f.x, f.y + f.h - height, f.w, height)
    }
    /// Go back to the place it should have, in case macOS moved it.
    pub fn settle(&self) {
        self.window.place(Bar::frame(&self.screen));
        if !self.hidden {
            self.window.show();
        }
    }
    pub fn hide(&mut self, hidden: bool) {
        if std::mem::replace(&mut self.hidden, hidden) != hidden {
            if hidden { self.window.hide() } else { self.window.show() }
        }
    }

    pub fn new(screen: &Screen, theme: Theme) -> Bar {
        let window = Window::new(Bar::frame(screen), false);
        window.show();
        Bar { window, screen: screen.clone(), islands: vec![], items: HashMap::new(), theme, hover: None, open: None, hidden: false }
    }

    pub fn show(&mut self, islands: &[Island], fonts: &mut Fonts, theme: Theme) {
        let repaint = self.theme != theme;
        self.theme = theme;
        while self.islands.len() > islands.len() {
            let (l, reach, _) = self.islands.pop().expect("there are more");
            l.remove();
            reach.remove();
        }
        while self.islands.len() < islands.len() {
            let (l, reach) = (Layer::new(), Layer::new());
            self.window.root.add(&reach);
            self.window.root.add(&l);
            l.radius(ISLAND_RADIUS);
            self.islands.push((l, reach, None));
        }
        for (i, (l, reach, was)) in islands.iter().zip(&mut self.islands) {
            if was.is_none() || repaint {
                l.fill(fade(theme.bg, 0xf2));
                l.border(1.0, theme.overlay);
                // All but invisible: a click at the very top of the screen still hits the item below.
                reach.fill(fade(theme.bg, 3));
            }
            if *was != Some(i.rect) {
                l.frame(Rect { y: i.rect.y + TOP, ..i.rect });
                reach.frame(Rect { y: 0.0, h: i.rect.y + TOP + i.rect.h / 2.0, ..i.rect });
                *was = Some(i.rect);
            }
        }
        let wanted: Vec<&Placed> = islands.iter().flat_map(|i| &i.items).collect();
        self.items.retain(|p, i| {
            let keep = wanted.iter().any(|w| w.look.part == *p);
            if !keep {
                [&i.back, &i.icon.layer, &i.label.layer].into_iter().for_each(Layer::remove);
            }
            keep
        });
        for w in wanted {
            let new = !self.items.contains_key(&w.look.part);
            let root = &self.window.root;
            let item = self.items.entry(w.look.part.clone()).or_insert_with(|| {
                let back = Layer::new();
                back.level(1.0);
                root.add(&back);
                Item { back, icon: Label::new(root), label: Label::new(root), placed: None }
            });
            if item.placed.as_ref() != Some(w) || repaint {
                item.placed = Some(w.clone());
                let part = w.look.part.clone();
                if new { animate(0.0, || self.paint(&part, fonts)) } else { self.paint(&part, fonts) }
            }
        }
    }

    /// Bring one item's layers up to date with its place and the pointer.
    fn paint(&mut self, part: &Part, fonts: &mut Fonts) {
        let (hover, open, t, scale) = (self.hover.as_ref() == Some(part), self.open.as_ref() == Some(part), self.theme, self.screen.scale);
        let Some(Item { back, icon, label, placed: Some(p) }) = self.items.get_mut(part) else { return };
        let middle = TOP + BAR / 2.0;
        let mut word = p.look.label.clone();
        let mut r = Rect { y: p.rect.y + TOP, ..p.rect };
        match (p.look.pill, p.look.chip) {
            (Some(pill), _) => {
                let idle = pill.color != t.accent;
                back.fill(if hover && idle { fade(t.accent, 0x73) } else { pill.color });
                back.radius(pill.radius);
                if let Some(w) = word.as_mut().filter(|_| hover && idle) {
                    w.color = t.text;
                }
            }
            (None, Some((left, right))) => {
                r = Rect { x: r.x + left, w: r.w - left - right, ..r };
                back.radius(CHIP_RADIUS);
                // At rest the same color without opacity, not black, which would show on the way.
                back.fill(if open { fade(t.accent, 0x59) } else { fade(t.text, if hover { 0x33 } else { 0 }) });
            }
            (None, None) => {}
        }
        back.frame(r);
        icon.set(fonts, p.look.icon.as_ref(), 1e4, scale);
        icon.at(p.icon_x, middle);
        label.set(fonts, word.as_ref(), 1e4, scale);
        label.at(p.label_x, middle);
    }

    /// The item at a point of the window, if it responds. Items reach over the whole height.
    pub fn at(&self, p: Point) -> Option<Part> {
        let hit = |i: &&Placed| (i.look.chip.is_some() || i.look.pill.is_some()) && p.x >= i.rect.x - i.look.pads[0].min(3.0) && p.x < i.rect.right() + i.look.pads[5].min(3.0);
        let inside = self.islands.iter().any(|i| i.2.is_some_and(|r| p.x >= r.x && p.x < r.right())) && p.y < TOP + BAR;
        self.items.values().filter_map(|i| i.placed.as_ref()).find(hit).filter(|_| inside).map(|i| i.look.part.clone())
    }
    pub fn point(&mut self, at: Option<Part>, fonts: &mut Fonts) {
        if self.hover != at {
            let old = std::mem::replace(&mut self.hover, at.clone());
            for (p, secs) in [(old, LIGHT_DOWN), (at, LIGHT_UP)] {
                if let Some(p) = p {
                    animate(secs, || self.paint(&p, fonts));
                }
            }
        }
    }
    pub fn set_open(&mut self, part: Option<Part>, fonts: &mut Fonts) {
        if self.open != part {
            for p in [std::mem::replace(&mut self.open, part.clone()), part].into_iter().flatten() {
                animate(LIGHT_UP, || self.paint(&p, fonts));
            }
        }
    }
    /// Light up briefly, for a click that opens no menu.
    pub fn flash(&mut self, part: &Part) {
        let t = self.theme;
        if let Some(i) = self.items.get(part).filter(|i| i.placed.as_ref().is_some_and(|p| p.look.chip.is_some())) {
            animate(0.0, || i.back.fill(fade(t.accent, 0x59)));
            animate(0.25, || i.back.fill(fade(t.text, 0x33)));
        }
    }
    /// Left and right end of an item, in the screen's coordinates.
    pub fn span(&self, part: &Part) -> Option<(f64, f64)> {
        let p = self.items.get(part)?.placed.as_ref()?;
        Some((p.rect.x, p.rect.right()))
    }
}
