//! The heading picker: type a few letters and pick a heading from the outline.

use crate::links::{OutlineItem, Target};
use crate::ui::{self, Bitmap, CARET, Rgb, TextRenderer};

const ROWS: usize = 12;
const BG: Rgb = [0x24, 0x24, 0x2a];
const BORDER: Rgb = [0x5a, 0x5a, 0x66];
const TEXT: Rgb = [0xe4, 0xe4, 0xe8];
const DIM: Rgb = [0x8a, 0x8a, 0x96];
const ACCENT: Rgb = [0xff, 0xc8, 0x57];
const SELECTED: Rgb = [0x34, 0x3f, 0x5c];

/// Match a query against a text. Every query character must appear in order, ignoring case.
/// Returns a score (higher is better) and the matched character positions.
pub fn fuzzy(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let q: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    let t: Vec<char> = text.chars().collect();
    let lower: Vec<char> = t.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    if q.is_empty() {
        return Some((0, Vec::new()));
    }
    if q.len() > t.len() {
        return None;
    }
    let (n, m) = (t.len(), q.len());
    const NONE: i32 = i32::MIN / 2;
    // best[j][i]: best score with the first j+1 query characters, the last one matched at text[i].
    let mut best = vec![vec![NONE; n]; m];
    let mut from = vec![vec![usize::MAX; n]; m];
    for j in 0..m {
        for i in j..n {
            if lower[i] != q[j] {
                continue;
            }
            let boundary = i == 0 || !t[i - 1].is_alphanumeric();
            let mut gain = 16 + if boundary { 12 } else { 0 } + if i == 0 { 6 } else { 0 };
            if t[i].is_uppercase() && i > 0 && t[i - 1].is_lowercase() {
                gain += 8;
            }
            if j == 0 {
                best[j][i] = gain - i as i32 / 2;
                continue;
            }
            for k in (j - 1)..i {
                if best[j - 1][k] == NONE {
                    continue;
                }
                let link = if k + 1 == i { 14 } else { -((i - k - 1) as i32).min(8) };
                let score = best[j - 1][k] + gain + link;
                if score > best[j][i] {
                    best[j][i] = score;
                    from[j][i] = k;
                }
            }
        }
    }
    let (mut i, score) = (0..n).map(|i| (i, best[m - 1][i])).max_by_key(|&(_, s)| s).filter(|&(_, s)| s > NONE)?;
    let mut idx = vec![0; m];
    for j in (0..m).rev() {
        idx[j] = i;
        if j > 0 {
            i = from[j][i];
        }
    }
    // A shorter title is a closer match.
    Some((score - n as i32 / 4, idx))
}

struct Hit {
    item: usize,
    positions: Vec<usize>,
}

pub struct Picker {
    pub query: String,
    hits: Vec<Hit>,
    selected: usize,
    top: usize,
}

impl Picker {
    pub fn new(items: &[OutlineItem]) -> Self {
        let mut p = Self { query: String::new(), hits: Vec::new(), selected: 0, top: 0 };
        p.update(items);
        p
    }

    /// Find the headings again after the query changed.
    pub fn update(&mut self, items: &[OutlineItem]) {
        let mut scored: Vec<(i32, usize, Vec<usize>)> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.target.is_some())
            .filter_map(|(i, it)| fuzzy(&self.query, &it.title).map(|(s, p)| (s, i, p)))
            .collect();
        // With no query, keep the order of the document.
        if !self.query.trim().is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        }
        self.hits = scored.into_iter().map(|(_, item, positions)| Hit { item, positions }).collect();
        self.selected = 0;
        self.top = 0;
    }

    pub fn step(&mut self, delta: i32) {
        let n = self.hits.len();
        if n == 0 {
            return;
        }
        self.selected = (self.selected as i32 + delta).rem_euclid(n as i32) as usize;
        if self.selected < self.top {
            self.top = self.selected;
        } else if self.selected >= self.top + ROWS {
            self.top = self.selected + 1 - ROWS;
        }
    }

    /// The outline item that Enter would go to.
    pub fn chosen(&self) -> Option<usize> {
        self.hits.get(self.selected).map(|h| h.item)
    }

    /// Changes when the picture of the picker changes.
    pub fn key(&self, dpr: f64, max_w: f64) -> String {
        format!("{}|{}|{}|{}|{}", self.query, self.selected, self.top, dpr, max_w)
    }

    pub fn render(&self, tr: &mut TextRenderer, items: &[OutlineItem], dpr: f64, max_w: f64) -> Bitmap {
        let size = (14.0 * dpr) as f32;
        let row_h = (28.0 * dpr).round();
        let input_h = (38.0 * dpr).round();
        let pad = (12.0 * dpr).round();
        let w = (640.0 * dpr).min(max_w).max(200.0) as usize;
        let shown = self.hits.len().clamp(1, ROWS);
        let h = (input_h + row_h * shown as f64 + pad / 2.0) as usize;

        let mut px = vec![0u8; w * h * 4];
        ui::fill(&mut px, w, BORDER, 0, 0, w, h);
        ui::fill(&mut px, w, BG, 1, 1, w - 1, h - 1);

        // The input line.
        if self.query.is_empty() {
            let end = tr.draw(&mut px, w, h, &CARET.to_string(), pad, input_h / 2.0, size, TEXT);
            tr.draw(&mut px, w, h, " Go to heading", end, input_h / 2.0, size, DIM);
        } else {
            tr.draw(&mut px, w, h, &format!("{}{CARET}", self.query), pad, input_h / 2.0, size, TEXT);
        }
        ui::fill(&mut px, w, BORDER, 1, input_h as usize - 1, w - 1, input_h as usize);

        if self.hits.is_empty() {
            tr.draw(&mut px, w, h, "No matching headings", pad, input_h + row_h / 2.0, size, DIM);
            return Bitmap { w, h, rgba: px };
        }
        let with_query = !self.query.trim().is_empty();
        for (n, hit) in self.hits.iter().skip(self.top).take(ROWS).enumerate() {
            let item = &items[hit.item];
            let top = input_h + row_h * n as f64;
            if self.top + n == self.selected {
                ui::fill(&mut px, w, SELECTED, 1, top as usize, w - 1, (top + row_h) as usize);
            }
            let mid = top + row_h / 2.0;
            let page = match &item.target {
                Some(Target::Page(p, _)) => format!("p. {}", p + 1),
                _ => String::new(),
            };
            let page_w = tr.width(&page, size);
            tr.draw(&mut px, w, h, &page, w as f64 - pad - page_w, mid, size, DIM);

            let indent = if with_query { 0.0 } else { f64::from(item.depth) * 14.0 * dpr };
            let x0 = pad + indent;
            let title = tr.fit(&item.title, size, w as f64 - x0 - 2.0 * pad - page_w);
            let mut x = x0;
            for (i, c) in title.chars().enumerate() {
                let color = if hit.positions.contains(&i) { ACCENT } else { TEXT };
                x = tr.draw(&mut px, w, h, &c.to_string(), x, mid, size, color);
            }
        }
        Bitmap { w, h, rgba: px }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_in_order_and_ignores_case() {
        assert!(fuzzy("req", "4. Requirements that drive firmware").is_some());
        assert!(fuzzy("zzz", "Requirements").is_none());
        assert!(fuzzy("tr", "rt").is_none());
    }

    #[test]
    fn prefers_word_starts_and_runs() {
        let a = fuzzy("boot", "W1. Boot and power-on chain").unwrap().0;
        let b = fuzzy("boot", "Bring-up and test, other things").unwrap_or((i32::MIN, vec![])).0;
        assert!(a > b);
        let (_, idx) = fuzzy("w2", "W2. R5 system-control firmware").unwrap();
        assert_eq!(idx, vec![0, 1]);
    }
}
