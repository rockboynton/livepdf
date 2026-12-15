//! The outline sidebar. It is drawn on the CPU into one bitmap that the GPU
//! shows on top of the pages.

use std::collections::HashSet;

use crate::links::{OutlineItem, Target};
use crate::ui::{self, Rgb, TextRenderer};

/// Width in logical pixels.
pub const WIDTH: f64 = 300.0;
const ROW_H: f64 = 26.0;
const TEXT_PX: f64 = 13.0;
const INDENT: f64 = 14.0;
const PAD: f64 = 8.0;
/// Space for the fold arrow before the text.
const ARROW: f64 = 16.0;

const BG: Rgb = [0x26, 0x26, 0x2b];
const HOVER: Rgb = [0x35, 0x35, 0x3c];
const CURRENT: Rgb = [0x2f, 0x3b, 0x55];
const TEXT: Rgb = [0xe4, 0xe4, 0xe8];
const ARROW_COLOR: Rgb = [0x9a, 0x9a, 0xa6];
const EDGE: Rgb = [0x4a, 0x4a, 0x52];

pub struct Sidebar {
    items: Vec<OutlineItem>,
    /// Folded items, by depth and title so that a reload keeps them.
    folded: HashSet<(u8, String)>,
    /// Item index of each visible row.
    rows: Vec<usize>,
    /// Scroll offset in physical pixels.
    pub scroll: f64,
}

/// What a click on a row does.
pub enum Click {
    Fold,
    Go(Target),
}

impl Sidebar {
    pub fn new() -> Self {
        Self { items: Vec::new(), folded: HashSet::new(), rows: Vec::new(), scroll: 0.0 }
    }

    pub fn set_items(&mut self, items: Vec<OutlineItem>) {
        self.items = items;
        self.rebuild();
    }

    pub fn items(&self) -> &[OutlineItem] {
        &self.items
    }

    fn has_children(&self, i: usize) -> bool {
        self.items.get(i + 1).is_some_and(|n| n.depth > self.items[i].depth)
    }

    fn rebuild(&mut self) {
        self.rows.clear();
        let mut hide_below: Option<u8> = None;
        for (i, item) in self.items.iter().enumerate() {
            if let Some(d) = hide_below {
                if item.depth > d {
                    continue;
                }
                hide_below = None;
            }
            self.rows.push(i);
            if self.has_children(i) && self.folded.contains(&(item.depth, item.title.clone())) {
                hide_below = Some(item.depth);
            }
        }
    }

    pub fn row_height(dpr: f64) -> f64 {
        (ROW_H * dpr).round()
    }

    pub fn width(dpr: f64) -> f64 {
        (WIDTH * dpr).round()
    }

    /// The row of an item, or of its closest visible parent.
    pub fn row_of_item(&self, item: usize) -> Option<usize> {
        let mut i = item;
        loop {
            if let Some(r) = self.rows.iter().position(|&x| x == i) {
                return Some(r);
            }
            let depth = self.items.get(i)?.depth;
            i = (0..i).rev().find(|&j| self.items[j].depth < depth)?;
        }
    }

    pub fn has_target(&self, row: usize) -> bool {
        self.rows.get(row).is_some_and(|&i| self.items[i].target.is_some())
    }

    /// The row under a y position, in window pixels.
    pub fn row_at(&self, y: f64, dpr: f64) -> Option<usize> {
        let row = ((y + self.scroll) / Self::row_height(dpr)).floor();
        (row >= 0.0 && (row as usize) < self.rows.len()).then_some(row as usize)
    }

    /// What a click at `x` on a row does. The arrow area folds a parent item.
    pub fn click(&mut self, row: usize, x: f64, dpr: f64) -> Option<Click> {
        let i = *self.rows.get(row)?;
        let item = &self.items[i];
        let arrow_end = (PAD + INDENT * f64::from(item.depth) + ARROW) * dpr;
        if self.has_children(i) && x < arrow_end {
            let key = (item.depth, item.title.clone());
            if !self.folded.remove(&key) {
                self.folded.insert(key);
            }
            self.rebuild();
            return Some(Click::Fold);
        }
        item.target.clone().map(Click::Go)
    }

    pub fn scroll_by(&mut self, dy: f64, height: f64, dpr: f64) {
        let content = self.rows.len() as f64 * Self::row_height(dpr);
        self.scroll = (self.scroll - dy).clamp(0.0, (content - height).max(0.0));
    }

    /// Keep a row on screen.
    pub fn reveal(&mut self, row: usize, height: f64, dpr: f64) {
        let h = Self::row_height(dpr);
        let (top, bottom) = (row as f64 * h, (row + 1) as f64 * h);
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + height {
            self.scroll = bottom - height;
        }
    }

    /// RGBA bitmap of the sidebar, `w` by `h` pixels.
    pub fn render(
        &self,
        tr: &mut TextRenderer,
        w: usize,
        h: usize,
        dpr: f64,
        hover: Option<usize>,
        current: Option<usize>,
    ) -> Vec<u8> {
        let mut px = vec![0u8; w * h * 4];
        ui::fill(&mut px, w, BG, 0, 0, w, h);
        let row_h = Self::row_height(dpr);
        let text_px = (TEXT_PX * dpr) as f32;
        let first = (self.scroll / row_h).floor() as usize;
        let last = (((self.scroll + h as f64) / row_h).ceil() as usize).min(self.rows.len());

        for row in first..last {
            let item = &self.items[self.rows[row]];
            let top = (row as f64 * row_h - self.scroll).round() as i64;
            let fill = if Some(row) == hover {
                Some(HOVER)
            } else if Some(row) == current {
                Some(CURRENT)
            } else {
                None
            };
            if let Some(c) = fill {
                let (y0, y1) = (top.max(0) as usize, (top + row_h as i64).clamp(0, h as i64) as usize);
                ui::fill(&mut px, w, c, 0, y0, w - 1, y1);
            }
            let x0 = (PAD + INDENT * f64::from(item.depth)) * dpr;
            let mid = top as f64 + row_h * 0.5;
            if self.has_children(self.rows[row]) {
                let folded = self.folded.contains(&(item.depth, item.title.clone()));
                arrow(&mut px, w, h, x0 + 5.0 * dpr, mid, 4.5 * dpr, folded);
            }
            let text_x = x0 + ARROW * dpr;
            let title = tr.fit(&item.title, text_px, w as f64 - text_x - PAD * dpr);
            tr.draw(&mut px, w, h, &title, text_x, mid, text_px, TEXT);
        }
        // Right edge.
        ui::fill(&mut px, w, EDGE, w - 1, 0, w, h);
        px
    }
}

/// A small triangle: it points right when folded and down when open.
fn arrow(px: &mut [u8], w: usize, h: usize, cx: f64, cy: f64, r: f64, folded: bool) {
    let (x0, x1) = ((cx - r).floor() as i64, (cx + r).ceil() as i64);
    let (y0, y1) = ((cy - r).floor() as i64, (cy + r).ceil() as i64);
    for y in y0..=y1 {
        for x in x0..=x1 {
            if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                continue;
            }
            let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
            // A triangle that points along u. Swapping the axes makes it point down.
            let (u, v) = if folded { (dx, dy) } else { (dy, -dx) };
            if u >= -r * 0.6 && u <= r * 0.6 && v.abs() <= (r * 0.6 - u) * 0.9 {
                let o = (y as usize * w + x as usize) * 4;
                px[o..o + 3].copy_from_slice(&ARROW_COLOR);
            }
        }
    }
}
