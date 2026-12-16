//! The key list that `?` shows.

use crate::ui::{self, Bitmap, Rgb, TextRenderer};

const BG: Rgb = [0x24, 0x24, 0x2a];
const BORDER: Rgb = [0x5a, 0x5a, 0x66];
const TEXT: Rgb = [0xe4, 0xe4, 0xe8];
const DIM: Rgb = [0x9a, 0x9a, 0xa6];
const ACCENT: Rgb = [0xff, 0xc8, 0x57];

type Section = (&'static str, &'static [(&'static str, &'static str)]);

const LEFT: &[Section] = &[
    (
        "Move",
        &[
            ("j  k  \u{2193}  \u{2191}", "Scroll"),
            ("d  u  Ctrl-d  Ctrl-u", "Half a page down, up"),
            ("Space  Shift-Space", "Page down, up"),
            ("gg  G", "Top, bottom"),
            (":  then a number", "Go to a page"),
            ("b  Backspace  Back button", "Back to where you were"),
        ],
    ),
    (
        "Select and copy",
        &[
            ("Drag", "Select text"),
            ("Double-click", "Select a word"),
            ("Triple-click", "Select a sentence"),
            ("y  Cmd-C", "Copy the selection"),
            ("Esc", "Clear the selection and the marks"),
        ],
    ),
];

const RIGHT: &[Section] = &[
    (
        "Find",
        &[
            ("/  Cmd-F", "Search the text"),
            ("n  N", "Next, previous match"),
            ("t  Cmd-P", "Go to a heading"),
            ("f", "Follow a link with the keyboard"),
            ("o", "Show or hide the outline"),
        ],
    ),
    (
        "View",
        &[
            ("+  -", "Zoom in, out"),
            ("0", "Fit the page width"),
            ("a", "Fit the page height"),
            ("s", "Two pages side by side"),
            ("Pinch  Cmd-scroll", "Zoom"),
        ],
    ),
    (
        "Other",
        &[
            ("P", "Open the print dialog"),
            ("R", "Show the file in the file manager"),
            ("?", "Show or hide this help"),
            ("q", "Quit"),
        ],
    ),
];

pub fn render(tr: &mut TextRenderer, dpr: f64, max_w: f64) -> Bitmap {
    let size = (13.0 * dpr) as f32;
    let row_h = (24.0 * dpr).round();
    let head_h = (34.0 * dpr).round();
    let pad = (18.0 * dpr).round();
    let key_w = (150.0 * dpr).round();
    let col_w = (400.0 * dpr).round();

    let col_h = |sections: &[Section]| -> f64 {
        sections.iter().map(|(_, rows)| head_h + row_h * rows.len() as f64).sum()
    };
    let title_h = (40.0 * dpr).round();
    let foot_h = (36.0 * dpr).round();
    let w = ((2.0 * col_w + 3.0 * pad).min(max_w)).max(300.0) as usize;
    let h = (title_h + col_h(LEFT).max(col_h(RIGHT)) + foot_h) as usize;

    let mut px = vec![0u8; w * h * 4];
    ui::fill(&mut px, w, BORDER, 0, 0, w, h);
    ui::fill(&mut px, w, BG, 1, 1, w - 1, h - 1);
    tr.draw(&mut px, w, h, "Keys", pad, title_h / 2.0 + 4.0 * dpr, size * 1.2, TEXT);

    for (c, sections) in [LEFT, RIGHT].into_iter().enumerate() {
        let x0 = pad + c as f64 * (col_w + pad);
        let mut y = title_h;
        for (name, rows) in sections {
            tr.draw(&mut px, w, h, name, x0, y + head_h * 0.6, size, ACCENT);
            y += head_h;
            for (key, what) in *rows {
                let mid = y + row_h / 2.0;
                tr.draw(&mut px, w, h, key, x0, mid, size, TEXT);
                let what = tr.fit(what, size, col_w - key_w - pad);
                tr.draw(&mut px, w, h, &what, x0 + key_w, mid, size, DIM);
                y += row_h;
            }
        }
    }
    tr.draw(&mut px, w, h, "Press any key to close", pad, h as f64 - foot_h / 2.0, size, DIM);
    Bitmap { w, h, rgba: px }
}
