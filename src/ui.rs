//! Text and small boxes drawn on the CPU. The GPU shows the bitmaps.

use std::collections::HashMap;

use fontdue::{Font, FontSettings};

const FONT: &[u8] = include_bytes!("../assets/Inter.ttf");

pub type Rgb = [u8; 3];

/// In a text, this character is a thin text cursor. The font has no glyph for one.
pub const CARET: char = '\u{1}';

pub struct TextRenderer {
    font: Font,
    glyphs: HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>,
}

impl TextRenderer {
    pub fn new() -> Self {
        Self {
            font: Font::from_bytes(FONT, FontSettings::default()).expect("load font"),
            glyphs: HashMap::new(),
        }
    }

    pub fn advance(&self, ch: char, size: f32) -> f64 {
        if ch == CARET {
            return f64::from(size) * 0.2;
        }
        f64::from(self.font.metrics(ch, size).advance_width)
    }

    pub fn width(&self, text: &str, size: f32) -> f64 {
        text.chars().map(|c| self.advance(c, size)).sum()
    }

    /// Cut the text with an ellipsis so that it fits in `max` pixels.
    pub fn fit(&self, text: &str, size: f32, max: f64) -> String {
        if self.width(text, size) <= max {
            return text.to_owned();
        }
        let ellipsis = self.advance('…', size);
        let mut out = String::new();
        let mut used = 0.0;
        for c in text.chars() {
            let a = self.advance(c, size);
            if used + a + ellipsis > max {
                break;
            }
            out.push(c);
            used += a;
        }
        out.push('…');
        out
    }

    /// Draw one line of text and return where it ends. `mid_y` is the vertical center of the line.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, px: &mut [u8], w: usize, h: usize, text: &str, x: f64, mid_y: f64, size: f32, color: Rgb) -> f64 {
        let Some(lines) = self.font.horizontal_line_metrics(size) else { return x };
        let baseline = (mid_y + f64::from(lines.ascent + lines.descent) / 2.0).round() as i64;
        let mut x = x;
        for ch in text.chars() {
            let advance = self.advance(ch, size);
            if ch == CARET {
                let bar = (f64::from(size) / 12.0).round().max(1.0) as usize;
                let x0 = (x + advance / 2.0).round() as usize;
                let y0 = (baseline as f64 - f64::from(size) * 0.9).max(0.0) as usize;
                let y1 = ((baseline as f64 + f64::from(size) * 0.25) as usize).min(h);
                fill(px, w, color, x0, y0, x0 + bar, y1);
            } else {
                self.blit(px, w, h, ch, x, baseline, size, color);
            }
            x += advance;
        }
        x
    }

    #[allow(clippy::too_many_arguments)]
    fn blit(&mut self, px: &mut [u8], w: usize, h: usize, ch: char, x: f64, baseline: i64, size: f32, color: Rgb) {
        let font = &self.font;
        let (m, bitmap) = self.glyphs.entry((ch, size.to_bits())).or_insert_with(|| font.rasterize(ch, size));
        let gx = x.round() as i64 + i64::from(m.xmin);
        let gy = baseline - m.height as i64 - i64::from(m.ymin);
        for row in 0..m.height {
            let y = gy + row as i64;
            if y < 0 || y >= h as i64 {
                continue;
            }
            for col in 0..m.width {
                let x = gx + col as i64;
                if x < 0 || x >= w as i64 {
                    continue;
                }
                let a = u32::from(bitmap[row * m.width + col]);
                if a == 0 {
                    continue;
                }
                let o = (y as usize * w + x as usize) * 4;
                for c in 0..3 {
                    let dst = u32::from(px[o + c]);
                    px[o + c] = ((u32::from(color[c]) * a + dst * (255 - a)) / 255) as u8;
                }
            }
        }
    }
}

pub fn fill(px: &mut [u8], w: usize, color: Rgb, x0: usize, y0: usize, x1: usize, y1: usize) {
    for y in y0..y1 {
        for x in x0..x1.min(w) {
            let o = (y * w + x) * 4;
            px[o..o + 3].copy_from_slice(&color);
            px[o + 3] = 255;
        }
    }
}

pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// A box with a one pixel border and lines of text. Long lines are cut with an ellipsis.
#[allow(clippy::too_many_arguments)]
pub fn label(tr: &mut TextRenderer, lines: &[String], dpr: f64, max_w: f64, bg: Rgb, border: Rgb, fg: Rgb) -> Bitmap {
    let size = (13.0 * dpr) as f32;
    let pad = (8.0 * dpr).round();
    let line_h = (20.0 * dpr).round();
    let lines: Vec<String> = lines.iter().map(|l| tr.fit(l, size, max_w - 2.0 * pad)).collect();
    let text_w = lines.iter().map(|l| tr.width(l, size)).fold(0.0, f64::max);
    let w = (text_w + 2.0 * pad).ceil().max(1.0) as usize;
    let h = (line_h * lines.len() as f64 + pad).ceil().max(1.0) as usize;
    let mut rgba = vec![0u8; w * h * 4];
    fill(&mut rgba, w, border, 0, 0, w, h);
    fill(&mut rgba, w, bg, 1, 1, w - 1, h - 1);
    for (i, line) in lines.iter().enumerate() {
        let mid = pad / 2.0 + line_h * (i as f64 + 0.5);
        tr.draw(&mut rgba, w, h, line, pad, mid, size, fg);
    }
    Bitmap { w, h, rgba }
}

/// A small label for a short text, such as a link hint.
pub fn badge(tr: &mut TextRenderer, text: &str, dpr: f64, bg: Rgb, border: Rgb, fg: Rgb) -> Bitmap {
    let size = (12.0 * dpr) as f32;
    let pad = (4.0 * dpr).round();
    let w = (tr.width(text, size) + 2.0 * pad).ceil().max(1.0) as usize;
    let h = (18.0 * dpr).round().max(1.0) as usize;
    let mut rgba = vec![0u8; w * h * 4];
    fill(&mut rgba, w, border, 0, 0, w, h);
    fill(&mut rgba, w, bg, 1, 1, w - 1, h - 1);
    tr.draw(&mut rgba, w, h, text, pad, h as f64 / 2.0, size, fg);
    Bitmap { w, h, rgba }
}
