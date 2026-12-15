//! Page text with positions, for search and copy.

use hayro::{
    hayro_interpret::{
        BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
        InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
        kurbo::{Affine, BezPath, Point, Rect},
        font::GlyphRun,
        util::TransformExt,
    },
    hayro_syntax::page::Page,
};

/// One character and its box. The box is in points, with the origin at the top left of the page.
#[derive(Clone, Copy, Debug)]
pub struct Ch {
    pub c: char,
    pub rect: [f32; 4],
}

#[derive(Clone, Debug, Default)]
pub struct PageText {
    /// In the order the page draws them. Typst draws in reading order.
    pub chars: Vec<Ch>,
}

struct Collector {
    chars: Vec<Ch>,
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let glyphs = run.glyphs();
        let origins: Vec<(Affine, Point)> = glyphs
            .iter()
            .map(|g| {
                let t = props.transform * g.transform();
                (t, t * Point::ZERO)
            })
            .collect();
        for (i, g) in glyphs.iter().enumerate() {
            let Some(text) = g.as_unicode() else { continue };
            let (t, o) = origins[i];
            // Glyph outlines use 1000 units to the em.
            let up = t * Point::new(0.0, 1000.0) - o;
            let em = up.hypot();
            if em < 1.0 {
                continue;
            }
            // Width: the distance to the next glyph on the same baseline, else half an em.
            let width = match origins.get(i + 1) {
                Some((_, n)) if (n.y - o.y).abs() < em * 0.5 && n.x > o.x => n.x - o.x,
                _ => em * 0.5,
            };
            let (x0, x1) = (o.x, o.x + width);
            let (y0, y1) = (o.y + up.y * 0.8, o.y - up.y * 0.2);
            let rect = [x0 as f32, y0.min(y1) as f32, x1 as f32, y0.max(y1) as f32];
            let s: String = match text {
                hayro::hayro_interpret::hayro_cmap::BfString::Char(c) => c.to_string(),
                hayro::hayro_interpret::hayro_cmap::BfString::String(s) => s,
            };
            // A string for one glyph (a ligature) shares the box between its characters.
            let n = s.chars().count().max(1) as f32;
            for (k, c) in s.chars().enumerate() {
                let w = (rect[2] - rect[0]) / n;
                let r = [rect[0] + w * k as f32, rect[1], rect[0] + w * (k + 1) as f32, rect[3]];
                self.chars.push(Ch { c, rect: r });
            }
        }
    }
}

pub fn extract(pages: &[Page<'_>]) -> Vec<PageText> {
    let cache = InterpreterCache::new();
    pages
        .iter()
        .map(|page| {
            let (w, h) = page.render_dimensions();
            let mut ctx = Context::new(
                page.initial_transform(true).to_kurbo(),
                Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
                &cache,
                page.xref(),
                InterpreterSettings::default(),
            );
            let mut device = Collector { chars: Vec::new() };
            interpret_page(page, &mut ctx, &mut device);
            PageText { chars: device.chars }
        })
        .collect()
}

impl PageText {
    fn height(&self, i: usize) -> f32 {
        let r = self.chars[i].rect;
        (r[3] - r[1]).max(1.0)
    }

    /// Whether character `i` is on a new line after character `i - 1`.
    fn starts_line(&self, i: usize) -> bool {
        if i == 0 {
            return false;
        }
        let (a, b) = (self.chars[i - 1].rect, self.chars[i].rect);
        let h = self.height(i);
        (b[1] + b[3] - a[1] - a[3]).abs() > h || b[0] < a[0] - h
    }

    /// Whether to put a space before character `i` that the text does not hold.
    fn gap_before(&self, i: usize) -> bool {
        if i == 0 || self.starts_line(i) {
            return false;
        }
        let (a, b) = (self.chars[i - 1], self.chars[i]);
        !a.c.is_whitespace() && !b.c.is_whitespace() && b.rect[0] - a.rect[2] > self.height(i) * 0.25
    }

    /// Text and line breaks between characters, as the reader sees them.
    /// `start..end` is a range of character indexes.
    fn push_text(&self, start: usize, end: usize, out: &mut String) {
        for i in start..end.min(self.chars.len()) {
            if i > start && self.starts_line(i) {
                out.push('\n');
            } else if self.gap_before(i) {
                out.push(' ');
            }
            out.push(self.chars[i].c);
        }
    }

    /// One box for each line of the range.
    pub fn line_rects(&self, start: usize, end: usize) -> Vec<[f32; 4]> {
        let mut out: Vec<[f32; 4]> = Vec::new();
        for i in start..end.min(self.chars.len()) {
            let r = self.chars[i].rect;
            match out.last_mut() {
                Some(last) if !self.starts_line(i) => {
                    last[0] = last[0].min(r[0]);
                    last[1] = last[1].min(r[1]);
                    last[2] = last[2].max(r[2]);
                    last[3] = last[3].max(r[3]);
                }
                _ => out.push(r),
            }
        }
        out
    }

    /// The word around character `i`, as an inclusive range of indexes. A word runs between
    /// spaces, so an ID such as SLR-F-001 stays whole. Punctuation at its ends is left out.
    pub fn word_at(&self, i: usize) -> (usize, usize) {
        let n = self.chars.len();
        if i >= n || self.chars[i].c.is_whitespace() {
            return (i, i);
        }
        let joined = |j: usize| !self.starts_line(j) && !self.gap_before(j) && !self.chars[j].c.is_whitespace();
        let (mut start, mut end) = (i, i);
        while start > 0 && joined(start) && !self.chars[start - 1].c.is_whitespace() {
            start -= 1;
        }
        while end + 1 < n && joined(end + 1) {
            end += 1;
        }
        let edge = |c: char| ".,;:!?()[]{}<>\"'\u{201c}\u{201d}\u{2018}\u{2019}".contains(c);
        let (mut s, mut e) = (start, end);
        while s < e && edge(self.chars[s].c) {
            s += 1;
        }
        while e > s && edge(self.chars[e].c) {
            e -= 1;
        }
        if (s..=e).contains(&i) { (s, e) } else { (i, i) }
    }

    /// A gap between lines that is larger than a line break inside a paragraph.
    fn paragraph_break(&self, i: usize) -> bool {
        if i == 0 || !self.starts_line(i) {
            return false;
        }
        let (a, b) = (self.chars[i - 1].rect, self.chars[i].rect);
        b[1] - a[3] > self.height(i) * 0.45
    }

    /// Whether character `k` ends a sentence. A full stop after a number or a short
    /// abbreviation such as "1." or "e.g." does not.
    fn ends_sentence(&self, k: usize) -> bool {
        let c = self.chars[k].c;
        if !matches!(c, '.' | '!' | '?') {
            return false;
        }
        let followed = k + 1 >= self.chars.len()
            || self.chars[k + 1].c.is_whitespace()
            || self.starts_line(k + 1)
            || self.gap_before(k + 1);
        if !followed {
            return false;
        }
        if c == '.' {
            let mut j = k;
            while j > 0 && !self.chars[j - 1].c.is_whitespace() && !self.starts_line(j) && !self.gap_before(j) {
                j -= 1;
            }
            let word: String = self.chars[j..k].iter().map(|c| c.c).collect();
            if word.chars().count() <= 1 || word.chars().all(|c| c.is_ascii_digit()) || word.contains('.') {
                return false;
            }
        }
        true
    }

    /// The sentence around character `i`, as an inclusive range of indexes. A sentence also ends
    /// at a paragraph break and at the end of the page text.
    pub fn sentence_at(&self, i: usize) -> (usize, usize) {
        let n = self.chars.len();
        if i >= n {
            return (i, i);
        }
        let mut start = i;
        while start > 0 && i - start < 600 && !self.ends_sentence(start - 1) && !self.paragraph_break(start) {
            start -= 1;
        }
        while start < i && self.chars[start].c.is_whitespace() {
            start += 1;
        }
        let mut end = i;
        while end + 1 < n && end - i < 600 && !self.ends_sentence(end) && !self.paragraph_break(end + 1) {
            end += 1;
        }
        (start, end)
    }

    /// The character closest to a point, in points from the top left of the page.
    pub fn nearest(&self, x: f32, y: f32) -> Option<usize> {
        let dist = |r: &[f32; 4]| {
            let dx = (r[0] - x).max(x - r[2]).max(0.0);
            let dy = (r[1] - y).max(y - r[3]).max(0.0);
            // A line match counts more than a column match.
            dx * dx + dy * dy * 4.0
        };
        (0..self.chars.len()).min_by(|&a, &b| dist(&self.chars[a].rect).total_cmp(&dist(&self.chars[b].rect)))
    }
}

/// A place in the text: page and character index.
pub type Pos = (usize, usize);

/// The text from `a` up to and including `b`, in either order.
pub fn copy_text(texts: &[PageText], a: Pos, b: Pos) -> String {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    let mut out = String::new();
    for page in a.0..=b.0 {
        let Some(t) = texts.get(page) else { continue };
        let start = if page == a.0 { a.1 } else { 0 };
        let end = if page == b.0 { b.1 + 1 } else { t.chars.len() };
        if !out.is_empty() {
            out.push('\n');
        }
        t.push_text(start, end, &mut out);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Match {
    pub page: usize,
    /// Character indexes, `end` not included.
    pub start: usize,
    pub end: usize,
}

/// Find a text, ignoring case. A line break matches a space.
pub fn search(texts: &[PageText], query: &str) -> Vec<Match> {
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let q: Vec<char> = query.trim().chars().map(fold).collect();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (page, t) in texts.iter().enumerate() {
        // The page text, with the spaces and line breaks that the reader sees.
        let mut flow: Vec<(char, Option<usize>)> = Vec::new();
        for i in 0..t.chars.len() {
            if i > 0 && t.starts_line(i) {
                flow.push((' ', None));
            } else if t.gap_before(i) {
                flow.push((' ', None));
            }
            let c = t.chars[i].c;
            flow.push((if c.is_whitespace() { ' ' } else { fold(c) }, Some(i)));
        }
        let mut k = 0;
        while k + q.len() <= flow.len() {
            if flow[k..k + q.len()].iter().zip(&q).all(|(f, c)| f.0 == *c) {
                let hits = flow[k..k + q.len()].iter().filter_map(|f| f.1);
                if let (Some(start), Some(last)) = (hits.clone().next(), hits.last()) {
                    out.push(Match { page, start, end: last + 1 });
                }
                k += q.len();
            } else {
                k += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn dump_text() {
        let Some(path) = std::env::var_os("LIVEPDF_TEST_PDF") else { return };
        let pdf = hayro::hayro_syntax::Pdf::new(std::fs::read(path).unwrap()).unwrap();
        let text = super::extract(&pdf.pages()[..]);
        let p = &text[0];
        let s: String = p.chars.iter().take(300).map(|c| c.c).collect();
        eprintln!("page0: {} chars: {s:?}", p.chars.len());
        for c in p.chars.iter().take(4) {
            eprintln!("  {:?} {:?}", c.c, c.rect);
        }
        let hits = super::search(&text, "ncfl-020");
        eprintln!("search ncfl-020: {} hits, first {:?}", hits.len(), hits.first());
        if let Some(h) = hits.first() {
            eprintln!("copy: {:?}", super::copy_text(&text, (h.page, h.start), (h.page, h.end - 1)));
        }
        eprintln!("copy p0: {:?}", super::copy_text(&text, (0, 8), (0, 160)));
        let total: usize = text.iter().map(|p| p.chars.len()).sum();
        eprintln!("total chars {total}");
        // Fira Code is monospace: width over height shows the em scale.
        if let Some(c) = text.iter().flat_map(|p| &p.chars).find(|c| c.c == '#' ) {
            eprintln!("sample {:?} w={} h={}", c.c, c.rect[2]-c.rect[0], c.rect[3]-c.rect[1]);
        }
    }
}

#[cfg(test)]
mod word_tests {
    use super::*;

    /// A line of text with a box for each character, 5 wide, on one line.
    fn line(text: &str) -> PageText {
        let chars = text
            .chars()
            .enumerate()
            .map(|(i, c)| Ch { c, rect: [i as f32 * 5.0, 0.0, i as f32 * 5.0 + 5.0, 10.0] })
            .collect();
        PageText { chars }
    }

    fn pick(t: &PageText, (a, b): (usize, usize)) -> String {
        t.chars[a..=b].iter().map(|c| c.c).collect()
    }

    #[test]
    fn word_keeps_ids_whole_and_drops_punctuation() {
        let t = line("See SLR-F-001, then go.");
        assert_eq!(pick(&t, t.word_at(6)), "SLR-F-001");
        assert_eq!(pick(&t, t.word_at(21)), "go");
    }

    #[test]
    fn sentence_stops_at_full_stops_but_not_at_numbers() {
        let t = line("This is one. Section 4. is a list. Last one here.");
        let s = t.sentence_at(30);
        assert_eq!(pick(&t, s), "Section 4. is a list.");
        let t = line("First sentence. Second sentence ends here! Third?");
        assert_eq!(pick(&t, t.sentence_at(20)), "Second sentence ends here!");
    }
}
