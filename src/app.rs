//! The viewer: window events, layout, and what to draw.

use std::{collections::HashMap, sync::Arc, sync::mpsc, time::Instant};

use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::{Key, ModifiersState, NamedKey},
    window::{CursorIcon, Window, WindowId},
};

use crate::gpu::{self, Frame, Gpu, PageTexture, Quad};
use crate::help;
use crate::links::{Link, Target};
use crate::picker::Picker;
use crate::state::{self, Saved};
use crate::sidebar::{Click, Sidebar};
use crate::text::{self, Match, PageText, Pos};
use crate::ui::{self, Rgb, TextRenderer};
use crate::worker::{Ev, Req};

const GAP_PT: f64 = 8.0;
const BACKGROUND: [f64; 3] = [0.19, 0.19, 0.21];
const WHITE: [f32; 4] = [1.0; 4];
// Premultiplied colors for the highlights.
const MATCH_TINT: [f32; 4] = [0.40, 0.34, 0.0, 0.40];
const CURRENT_TINT: [f32; 4] = [0.55, 0.275, 0.0, 0.55];
const SELECT_TINT: [f32; 4] = [0.0875, 0.175, 0.35, 0.35];

const PROMPT_COLORS: (Rgb, Rgb, Rgb) = ([0x2a, 0x2a, 0x31], [0x5a, 0x5a, 0x66], [0xee, 0xee, 0xf2]);
const BANNER_COLORS: (Rgb, Rgb, Rgb) = ([0x5c, 0x1f, 0x1f], [0xb0, 0x40, 0x40], [0xff, 0xe4, 0xe4]);
const TIP_COLORS: (Rgb, Rgb, Rgb) = ([0x1c, 0x1c, 0x20], [0x55, 0x55, 0x60], [0xe4, 0xe4, 0xe8]);

struct Entry {
    epoch: u64,
    scale: u32,
    texture: Arc<PageTexture>,
}

/// A small bitmap box that the GPU shows over the pages.
struct Overlay {
    key: String,
    texture: Arc<PageTexture>,
    w: usize,
    h: usize,
}

#[derive(Clone, PartialEq)]
enum Mode {
    Normal,
    Search,
    Goto,
    Picker,
    Help,
    Hints,
}

/// A letter label on a link, for following it from the keyboard.
struct Hint {
    page: usize,
    link: usize,
    label: String,
    texture: Arc<PageTexture>,
    w: usize,
    h: usize,
}

const HINT_LETTERS: &[u8] = b"asdfghjkl";
const HINT_COLORS: (Rgb, Rgb, Rgb) = ([0xff, 0xd2, 0x4a], [0x8a, 0x6a, 0x08], [0x20, 0x18, 0x00]);

pub struct App {
    name: String,
    tx: mpsc::Sender<Req>,
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
    ui: TextRenderer,
    size: (u32, u32),
    dpr: f64,
    mods: ModifiersState,
    epoch: u64,
    sizes: Vec<(f32, f32)>,
    links: Vec<Vec<Link>>,
    texts: Vec<PageText>,
    tops: Vec<f64>,
    /// Left edge of each page in points, from the middle of the view.
    lefts: Vec<f64>,
    /// Width of the widest row of pages, in points.
    content_w: f64,
    /// Height of the tallest row of pages, in points.
    content_h: f64,
    /// The zoom is "fit page" (`a`): arrow keys, j and k move one page.
    page_mode: bool,
    /// Show two pages side by side.
    spread: bool,
    total: f64,
    /// Physical pixels per point.
    scale: f64,
    /// Top of the viewport, in points.
    scroll: f64,
    /// Horizontal offset, in physical pixels.
    scroll_x: f64,
    target: Option<f64>,
    history: Vec<f64>,
    fitted: bool,
    /// The zoom is "fit width", so keep it fitted when the view changes.
    fit: bool,
    cache: HashMap<usize, Entry>,
    sent: (u64, u32, Vec<usize>),
    last_frame: Instant,
    title: String,
    pending_g: bool,
    cursor: (f64, f64),
    press: Option<(f64, f64)>,
    left_down: bool,
    dragging: bool,
    cursor_icon: CursorIcon,
    // Sidebar.
    sidebar: Sidebar,
    sidebar_open: bool,
    sidebar_tex: Option<Arc<PageTexture>>,
    sidebar_key: Option<(u32, u32, Option<usize>, Option<usize>, u64, u64)>,
    sidebar_hover: Option<usize>,
    sidebar_ver: u64,
    // Prompt, search and selection.
    mode: Mode,
    input: String,
    matches: Vec<Match>,
    current_match: Option<usize>,
    search_origin: f64,
    anchor: Option<Pos>,
    selection: Option<(Pos, Pos)>,
    status: Option<String>,
    // Overlays.
    banner_text: Option<String>,
    banner: Option<Overlay>,
    prompt: Option<Overlay>,
    tip: Option<Overlay>,
    // Heading picker.
    picker: Option<Picker>,
    picker_view: Option<Overlay>,
    help_view: Option<Overlay>,
    hints: Vec<Hint>,
    hint_typed: String,
    click_count: u8,
    last_click: Option<(Instant, (f64, f64))>,
    // Position memory.
    state_key: String,
    restore: Option<Saved>,
    last_saved: Option<Saved>,
    last_save: Instant,
}

impl App {
    pub fn new(name: String, tx: mpsc::Sender<Req>, state_key: String) -> Self {
        Self {
            restore: state::load(&state_key),
            last_saved: None,
            last_save: Instant::now(),
            state_key,
            picker: None,
            picker_view: None,
            help_view: None,
            hints: Vec::new(),
            hint_typed: String::new(),
            click_count: 0,
            last_click: None,
            name,
            tx,
            window: None,
            gpu: None,
            ui: TextRenderer::new(),
            size: (0, 0),
            dpr: 1.0,
            mods: ModifiersState::empty(),
            epoch: 0,
            sizes: Vec::new(),
            links: Vec::new(),
            texts: Vec::new(),
            tops: Vec::new(),
            lefts: Vec::new(),
            content_w: 1.0,
            content_h: 1.0,
            spread: false,
            page_mode: false,
            total: 0.0,
            scale: 1.0,
            scroll: 0.0,
            scroll_x: 0.0,
            target: None,
            history: Vec::new(),
            fitted: false,
            fit: true,
            cache: HashMap::new(),
            sent: (0, 0, Vec::new()),
            last_frame: Instant::now(),
            title: String::new(),
            pending_g: false,
            cursor: (0.0, 0.0),
            press: None,
            left_down: false,
            dragging: false,
            cursor_icon: CursorIcon::Default,
            sidebar: Sidebar::new(),
            sidebar_open: false,
            sidebar_tex: None,
            sidebar_key: None,
            sidebar_hover: None,
            sidebar_ver: 0,
            mode: Mode::Normal,
            input: String::new(),
            matches: Vec::new(),
            current_match: None,
            search_origin: 0.0,
            anchor: None,
            selection: None,
            status: None,
            banner_text: None,
            banner: None,
            prompt: None,
            tip: None,
        }
    }

    // ------------------------------------------------------------ layout

    /// Width of the sidebar in physical pixels, or 0 when it is closed.
    fn sidebar_w(&self) -> f64 {
        if self.sidebar_open { Sidebar::width(self.dpr).min(f64::from(self.size.0) * 0.6) } else { 0.0 }
    }

    /// Width of the area that shows pages.
    fn view_w(&self) -> f64 {
        (f64::from(self.size.0) - self.sidebar_w()).max(1.0)
    }

    fn view_h_pt(&self) -> f64 {
        f64::from(self.size.1) / self.scale
    }

    fn max_page_w(&self) -> f64 {
        self.sizes.iter().map(|s| f64::from(s.0)).fold(1.0, f64::max)
    }

    fn max_page_h(&self) -> f64 {
        self.sizes.iter().map(|s| f64::from(s.1)).fold(1.0, f64::max)
    }

    fn layout(&mut self) {
        let per = if self.spread { 2 } else { 1 };
        let (mut y, mut wmax, mut hmax) = (0.0, 1.0_f64, 1.0_f64);
        self.tops.clear();
        self.lefts.clear();
        for row in self.sizes.chunks(per) {
            let w = row.iter().map(|s| f64::from(s.0)).sum::<f64>() + GAP_PT * (row.len() - 1) as f64;
            let h = row.iter().map(|s| f64::from(s.1)).fold(0.0, f64::max);
            let mut x = -w / 2.0;
            for &(pw, _) in row {
                self.tops.push(y);
                self.lefts.push(x);
                x += f64::from(pw) + GAP_PT;
            }
            y += h + GAP_PT;
            wmax = wmax.max(w);
            hmax = hmax.max(h);
        }
        self.total = (y - GAP_PT).max(0.0);
        self.content_w = wmax;
        self.content_h = hmax;
    }

    fn fit_width(&mut self) {
        if self.size.0 > 0 {
            let s = self.view_w() * 0.96 / self.content_w;
            self.set_scale(s);
            self.fit = true;
            self.scroll_x = 0.0;
        }
    }

    /// Zoom so that a whole row of pages fits in the window, and show the current page at the top.
    fn fit_page(&mut self) {
        if self.size.0 == 0 {
            return;
        }
        let page = self.current_page();
        let s = (self.view_w() * 0.96 / self.content_w).min(f64::from(self.size.1) / (self.content_h + GAP_PT));
        self.set_scale(s);
        self.fit = false;
        self.page_mode = true;
        self.scroll_x = 0.0;
        self.scroll = self.tops.get(page).map_or(0.0, |t| t - GAP_PT / 2.0);
        self.changed();
    }

    /// Keep "fit width" or "fit page" in step with a change of the view.
    fn refit(&mut self) {
        if self.fit {
            self.fit_width();
        } else if self.page_mode {
            self.fit_page();
        }
    }

    fn toggle_spread(&mut self) {
        let page = self.current_page();
        self.spread = !self.spread;
        self.layout();
        self.scroll = self.tops.get(page).copied().unwrap_or(0.0);
        self.target = None;
        self.refit();
        self.changed();
    }

    /// Open the print dialog. On macOS, this is the system dialog. Elsewhere, send the file to the default printer.
    fn print(&mut self) {
        self.status = Some(match print_file(&self.state_key) {
            Ok(true) => "Sent to the printer".to_owned(),
            Ok(false) => "Print canceled".to_owned(),
            Err(e) => format!("Print failed: {e}"),
        });
    }

    fn reveal(&self) {
        let path = std::path::Path::new(&self.state_key);
        let _ = if cfg!(target_os = "macos") {
            std::process::Command::new("open").arg("-R").arg(path).spawn()
        } else {
            std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn()
        };
    }

    fn set_scale(&mut self, s: f64) {
        let center = self.scroll + self.view_h_pt() / 2.0;
        let old = self.scale;
        // A page must fit in one texture.
        let limit = f64::from(self.gpu.as_ref().map_or(8192, |g| g.max_texture)) - 64.0;
        let max = (8.0 * self.dpr).min(limit / self.max_page_w().max(self.max_page_h()));
        self.scale = s.clamp(0.1 * self.dpr, max);
        self.page_mode = false;
        self.scroll = center - self.view_h_pt() / 2.0;
        self.scroll_x *= self.scale / old;
        self.target = None;
        self.clamp();
    }

    fn clamp(&mut self) {
        let max = (self.total - self.view_h_pt()).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max);
        let excess = (self.content_w * self.scale - self.view_w()).max(0.0) / 2.0;
        self.scroll_x = self.scroll_x.clamp(-excess, excess);
    }

    fn visible(&self) -> std::ops::Range<usize> {
        let bottom = self.scroll + self.view_h_pt();
        let first = self
            .sizes
            .iter()
            .zip(&self.tops)
            .position(|(s, t)| t + f64::from(s.1) > self.scroll)
            .unwrap_or(self.sizes.len());
        let end = self.tops.iter().position(|&t| t >= bottom).unwrap_or(self.sizes.len());
        first..end.max(first)
    }

    /// Page position in physical pixels: x, y, width, height.
    fn page_rect(&self, i: usize) -> [f64; 4] {
        let (pw, ph) = self.sizes[i];
        let (w, h) = (f64::from(pw) * self.scale, f64::from(ph) * self.scale);
        [
            self.sidebar_w() + self.view_w() / 2.0 + self.lefts[i] * self.scale - self.scroll_x,
            (self.tops[i] - self.scroll) * self.scale,
            w,
            h,
        ]
    }

    /// The page under a window position, and the position on the page in points.
    fn page_at(&self, cx: f64, cy: f64) -> Option<(usize, f32, f32)> {
        if cx < self.sidebar_w() {
            return None;
        }
        for i in self.visible() {
            let [x, y, w, h] = self.page_rect(i);
            if cx >= x && cx < x + w && cy >= y && cy < y + h {
                return Some((i, ((cx - x) / self.scale) as f32, ((cy - y) / self.scale) as f32));
            }
        }
        None
    }

    fn fresh(&self, i: usize) -> bool {
        let sf = (self.scale as f32).to_bits();
        self.cache.get(&i).is_some_and(|e| e.epoch == self.epoch && e.scale == sf)
    }

    fn current_page(&self) -> usize {
        let mid = self.scroll + self.view_h_pt() / 2.0;
        self.tops.iter().rposition(|&t| t <= mid).unwrap_or(0)
    }

    // ------------------------------------------------------------ rendering requests

    fn request_pages(&mut self) {
        if self.sizes.is_empty() {
            return;
        }
        let vis = self.visible();
        let lo = vis.start.saturating_sub(1);
        let hi = (vis.end + 1).min(self.sizes.len());
        let mid = (vis.start + vis.end) / 2;
        let mut pages: Vec<usize> = (lo..hi).filter(|&i| !self.fresh(i)).collect();
        pages.sort_by_key(|&i| i.abs_diff(mid));
        let sf = self.scale as f32;
        let key = (self.epoch, sf.to_bits(), pages);
        if key != self.sent {
            let _ = self.tx.send(Req::Want { epoch: self.epoch, scale: sf, pages: key.2.clone() });
            self.sent = key;
        }
        // Drop old bitmaps of pages that are far away.
        let (sf_bits, epoch) = (sf.to_bits(), self.epoch);
        self.cache.retain(|&i, e| {
            (e.epoch == epoch && e.scale == sf_bits) || (i + 3 >= vis.start && i <= vis.end + 3)
        });
    }

    fn redraw_soon(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn changed(&mut self) {
        self.clamp();
        self.request_pages();
        self.redraw_soon();
    }

    // ------------------------------------------------------------ movement

    fn scroll_to_page(&mut self, i: usize) {
        if let Some(&t) = self.tops.get(i) {
            self.target = Some(t);
            self.redraw_soon();
        }
    }

    fn scroll_by_px(&mut self, dy: f64) {
        let base = self.target.unwrap_or(self.scroll);
        self.target = Some(base + dy / self.scale);
        self.redraw_soon();
    }

    /// Move to the next or previous page, or row of pages.
    fn step_page(&mut self, forward: bool) {
        let now = self.target.unwrap_or(self.scroll);
        // In fit-page mode, half the gap shows above the page, so that the next page stays out of view.
        let bias = if self.page_mode { GAP_PT / 2.0 } else { 0.0 };
        let next = if forward {
            self.tops.iter().map(|t| t - bias).find(|&t| t > now + 0.5)
        } else {
            self.tops.iter().map(|t| t - bias).rev().find(|&t| t < now - 0.5)
        };
        self.target = Some(next.unwrap_or(if forward { self.total } else { 0.0 }));
        self.redraw_soon();
    }

    /// One step of the arrow keys, j and k: a page in fit-page mode, a few lines otherwise.
    fn step(&mut self, forward: bool, line: f64) {
        if self.page_mode {
            self.step_page(forward);
        } else {
            self.scroll_by_px(if forward { line } else { -line });
        }
    }

    fn zoom_by(&mut self, f: f64) {
        self.set_scale(self.scale * f);
        self.fit = false;
        self.changed();
    }

    fn follow(&mut self, target: Target) {
        match target {
            Target::Uri(uri) => {
                let ok = ["https://", "http://", "mailto:"].iter().any(|p| uri.starts_with(p));
                if ok {
                    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
                    let _ = std::process::Command::new(opener).arg(&uri).spawn();
                }
            }
            Target::Page(page, y) => {
                if let Some(&top) = self.tops.get(page) {
                    self.history.push(self.target.unwrap_or(self.scroll));
                    self.target = Some((top + f64::from(y) - 16.0).max(0.0));
                    self.redraw_soon();
                }
            }
        }
    }

    fn go_back(&mut self) {
        if let Some(t) = self.history.pop() {
            self.target = Some(t);
        }
    }

    // ------------------------------------------------------------ links, text and the pointer

    fn link_at(&self, cx: f64, cy: f64) -> Option<&Link> {
        let (page, px, py) = self.page_at(cx, cy)?;
        self.links.get(page)?.iter().find(|l| px >= l.rect[0] && px <= l.rect[2] && py >= l.rect[1] && py <= l.rect[3])
    }

    /// The character whose box holds a window position.
    fn char_under(&self, cx: f64, cy: f64) -> Option<Pos> {
        let (page, px, py) = self.page_at(cx, cy)?;
        let idx = self.texts.get(page)?.chars.iter().position(|c| {
            let r = c.rect;
            px >= r[0] && px <= r[2] && py >= r[1] && py <= r[3]
        })?;
        Some((page, idx))
    }

    /// The character closest to a window position.
    fn char_near(&self, cx: f64, cy: f64) -> Option<Pos> {
        let (page, px, py) = self.page_at(cx, cy)?;
        Some((page, self.texts.get(page)?.nearest(px, py)?))
    }

    fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection?;
        Some(text::copy_text(&self.texts, a, b))
    }

    fn copy_selection(&mut self) {
        let Some(text) = self.selected_text().filter(|t| !t.is_empty()) else { return };
        let n = text.chars().count();
        let ok = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).is_ok();
        self.status = Some(if ok { format!("Copied {n} characters") } else { "Could not copy".to_owned() });
        self.redraw_soon();
    }

    /// The outline entry that holds a place in the document.
    fn section_for(&self, page: usize, y: f32) -> Option<&str> {
        self.sidebar
            .items()
            .iter()
            .filter_map(|it| match &it.target {
                Some(Target::Page(p, yy)) if (*p, *yy) <= (page, y + 2.0) => Some((it.title.as_str(), (*p, *yy))),
                _ => None,
            })
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(t, _)| t)
    }

    fn tip_lines(&self, link: &Link) -> Vec<String> {
        match &link.target {
            Target::Uri(uri) => vec![uri.clone()],
            Target::Page(page, y) => match self.section_for(*page, *y) {
                Some(title) => vec![format!("{title}  (page {})", page + 1)],
                None => vec![format!("Page {}", page + 1)],
            },
        }
    }

    fn update_pointer(&mut self) {
        let in_sidebar = self.sidebar_open && self.cursor.0 < self.sidebar_w();
        let row = if in_sidebar { self.sidebar.row_at(self.cursor.1, self.dpr) } else { None };
        if row != self.sidebar_hover {
            self.sidebar_hover = row;
            self.redraw_soon();
        }
        let icon = if in_sidebar {
            if row.is_some_and(|r| self.sidebar.has_target(r)) { CursorIcon::Pointer } else { CursorIcon::Default }
        } else if self.link_at(self.cursor.0, self.cursor.1).is_some() {
            CursorIcon::Pointer
        } else if self.char_under(self.cursor.0, self.cursor.1).is_some() {
            CursorIcon::Text
        } else {
            CursorIcon::Default
        };
        if icon != self.cursor_icon {
            self.cursor_icon = icon;
            if let Some(w) = &self.window {
                w.set_cursor(icon);
            }
        }
        self.redraw_soon();
    }

    // ------------------------------------------------------------ search and prompt

    fn match_pos(&self, m: &Match) -> f64 {
        let y = self.texts[m.page].chars.get(m.start).map_or(0.0, |c| f64::from(c.rect[1]));
        self.tops[m.page] + y
    }

    fn show_match(&mut self, i: usize) {
        if let Some(m) = self.matches.get(i).copied() {
            self.current_match = Some(i);
            let pos = self.match_pos(&m);
            // Move only when the match is out of view.
            if pos < self.scroll + 20.0 / self.scale || pos > self.scroll + self.view_h_pt() * 0.85 {
                self.target = Some((pos - self.view_h_pt() * 0.3).max(0.0));
            }
            self.redraw_soon();
        }
    }

    fn run_search(&mut self, jump: bool) {
        self.matches = text::search(&self.texts, &self.input);
        self.current_match = None;
        if jump && !self.matches.is_empty() {
            let from = self.search_origin;
            let first = (0..self.matches.len()).find(|&i| self.match_pos(&self.matches[i]) >= from).unwrap_or(0);
            self.show_match(first);
        }
        self.redraw_soon();
    }

    fn step_match(&mut self, forward: bool) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        let i = match (self.current_match, forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, _) => 0,
        };
        self.show_match(i);
    }

    fn open_prompt(&mut self, mode: Mode) {
        self.mode = mode;
        self.input.clear();
        self.status = None;
        self.search_origin = self.scroll;
        self.redraw_soon();
    }

    fn clear_marks(&mut self) {
        self.matches.clear();
        self.current_match = None;
        self.selection = None;
        self.anchor = None;
        self.status = None;
        self.banner_text = None;
        self.redraw_soon();
    }

    fn open_picker(&mut self) {
        if self.sidebar.items().iter().any(|i| i.target.is_some()) {
            self.picker = Some(Picker::new(self.sidebar.items()));
            self.mode = Mode::Picker;
            self.status = None;
            self.redraw_soon();
        } else {
            self.status = Some("This PDF has no outline".to_owned());
            self.redraw_soon();
        }
    }

    fn picker_key(&mut self, event: &winit::event::KeyEvent) {
        let ctrl = self.mods.control_key();
        let Some(picker) = self.picker.as_mut() else {
            self.mode = Mode::Normal;
            return;
        };
        let mut chosen = None;
        let mut close = false;
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => close = true,
            Key::Named(NamedKey::Enter) => {
                chosen = picker.chosen();
                close = true;
            }
            Key::Named(NamedKey::ArrowDown | NamedKey::Tab) => picker.step(1),
            Key::Named(NamedKey::ArrowUp) => picker.step(-1),
            Key::Named(NamedKey::Backspace) => {
                picker.query.pop();
                picker.update(self.sidebar.items());
            }
            Key::Character(c) if ctrl && matches!(c.as_str(), "n" | "j") => picker.step(1),
            Key::Character(c) if ctrl && matches!(c.as_str(), "p" | "k") => picker.step(-1),
            Key::Character(c) if ctrl && c.as_str() == "[" => close = true,
            _ => {
                if ctrl || self.mods.super_key() {
                    return;
                }
                let Some(t) = &event.text else { return };
                let t: String = t.chars().filter(|c| !c.is_control()).collect();
                if !t.is_empty() {
                    picker.query.push_str(&t);
                    picker.update(self.sidebar.items());
                }
            }
        }
        if close {
            self.picker = None;
            self.picker_view = None;
            self.mode = Mode::Normal;
        }
        if let Some(target) = chosen.and_then(|i| self.sidebar.items().get(i)).and_then(|it| it.target.clone()) {
            self.follow(target);
        }
        self.redraw_soon();
    }

    fn enter_hints(&mut self) {
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        let left = self.sidebar_w();
        let mut found: Vec<(usize, usize, f64, f64)> = Vec::new();
        for page in self.visible() {
            let [x, y, ..] = self.page_rect(page);
            for (i, l) in self.links.get(page).into_iter().flatten().enumerate() {
                let (x0, y0) = (x + f64::from(l.rect[0]) * self.scale, y + f64::from(l.rect[1]) * self.scale);
                let (x1, y1) = (x + f64::from(l.rect[2]) * self.scale, y + f64::from(l.rect[3]) * self.scale);
                if x1 >= left && x0 <= w && y1 >= 0.0 && y0 <= h {
                    found.push((page, i, x0, y0));
                }
            }
        }
        // Reading order: top to bottom, then left to right.
        found.sort_by(|a, b| (a.0, (a.3 / 4.0).round() as i64, a.2 as i64).cmp(&(b.0, (b.3 / 4.0).round() as i64, b.2 as i64)));
        let n = HINT_LETTERS.len();
        found.truncate(n * n);
        if found.is_empty() {
            self.status = Some("No links in view".to_owned());
            self.redraw_soon();
            return;
        }
        let Some(gpu) = &self.gpu else { return };
        let two = found.len() > n;
        let hints: Vec<Hint> = found
            .iter()
            .enumerate()
            .map(|(k, &(page, link, ..))| {
                let label: String = if two {
                    [HINT_LETTERS[k / n], HINT_LETTERS[k % n]].iter().map(|&b| char::from(b)).collect()
                } else {
                    char::from(HINT_LETTERS[k]).to_string()
                };
                let bitmap = ui::badge(&mut self.ui, &label, self.dpr, HINT_COLORS.0, HINT_COLORS.1, HINT_COLORS.2);
                let texture = Arc::new(gpu.upload(bitmap.w as u32, bitmap.h as u32, &bitmap.rgba));
                Hint { page, link, label, texture, w: bitmap.w, h: bitmap.h }
            })
            .collect();
        self.hints = hints;
        self.hint_typed.clear();
        self.mode = Mode::Hints;
        self.status = None;
        self.redraw_soon();
    }

    fn leave_hints(&mut self) {
        self.hints.clear();
        self.hint_typed.clear();
        self.mode = Mode::Normal;
        self.redraw_soon();
    }

    fn hint_key(&mut self, event: &winit::event::KeyEvent) {
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => self.leave_hints(),
            Key::Named(NamedKey::Backspace) => {
                self.hint_typed.pop();
                self.redraw_soon();
            }
            _ => {
                let Some(t) = &event.text else { return };
                for c in t.chars().flat_map(char::to_lowercase) {
                    let mut next = self.hint_typed.clone();
                    next.push(c);
                    if self.hints.iter().any(|h| h.label.starts_with(&next)) {
                        self.hint_typed = next;
                    }
                }
                let chosen = self.hints.iter().find(|h| h.label == self.hint_typed).map(|h| (h.page, h.link));
                if let Some((page, link)) = chosen {
                    let target = self.links.get(page).and_then(|l| l.get(link)).map(|l| l.target.clone());
                    self.leave_hints();
                    if let Some(t) = target {
                        self.follow(t);
                    }
                }
                self.redraw_soon();
            }
        }
    }

    fn select_by_clicks(&mut self) -> bool {
        let Some((page, idx)) = self.char_under(self.cursor.0, self.cursor.1) else { return false };
        let t = &self.texts[page];
        let (a, b) = if self.click_count == 2 { t.word_at(idx) } else { t.sentence_at(idx) };
        self.selection = Some(((page, a), (page, b)));
        self.anchor = None;
        true
    }

    fn prompt_key(&mut self, event: &winit::event::KeyEvent) {
        match self.mode {
            Mode::Help => {
                self.mode = Mode::Normal;
                self.help_view = None;
                self.redraw_soon();
                return;
            }
            Mode::Hints => {
                self.hint_key(event);
                return;
            }
            _ => {}
        }
        if self.mode == Mode::Picker {
            self.picker_key(event);
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                if self.mode == Mode::Search {
                    self.matches.clear();
                    self.current_match = None;
                    self.target = Some(self.search_origin);
                }
                self.mode = Mode::Normal;
            }
            Key::Named(NamedKey::Enter) => {
                if self.mode == Mode::Goto {
                    if let Ok(n) = self.input.trim().parse::<usize>() {
                        let page = n.clamp(1, self.sizes.len().max(1)) - 1;
                        self.history.push(self.target.unwrap_or(self.scroll));
                        self.scroll_to_page(page);
                    }
                }
                self.mode = Mode::Normal;
            }
            Key::Named(NamedKey::Backspace) => {
                self.input.pop();
                if self.mode == Mode::Search {
                    self.run_search(true);
                }
            }
            _ => {
                let Some(t) = &event.text else { return };
                let t: String = t.chars().filter(|c| !c.is_control()).collect();
                if self.mode == Mode::Goto && !t.chars().all(|c| c.is_ascii_digit()) {
                    return;
                }
                self.input.push_str(&t);
                if self.mode == Mode::Search {
                    self.run_search(true);
                }
            }
        }
        self.redraw_soon();
    }

    fn prompt_lines(&self) -> Option<Vec<String>> {
        match self.mode {
            Mode::Search => {
                let info = if self.input.is_empty() {
                    String::new()
                } else if self.matches.is_empty() {
                    "   No matches".to_owned()
                } else {
                    format!("   {}/{}", self.current_match.map_or(0, |i| i + 1), self.matches.len())
                };
                Some(vec![format!("/{}{}{info}", self.input, ui::CARET)])
            }
            Mode::Picker | Mode::Help => None,
            Mode::Hints => Some(vec![format!("Follow link: {}{}", self.hint_typed, ui::CARET)]),
            Mode::Goto => Some(vec![format!(":{}{}   of {}", self.input, ui::CARET, self.sizes.len())]),
            Mode::Normal => {
                if let Some(s) = &self.status {
                    Some(vec![s.clone()])
                } else if !self.matches.is_empty() {
                    Some(vec![format!(
                        "/{}   {}/{}",
                        self.input,
                        self.current_match.map_or(0, |i| i + 1),
                        self.matches.len()
                    )])
                } else {
                    None
                }
            }
        }
    }

    // ------------------------------------------------------------ sidebar

    /// The outline row that holds the current position of the document.
    fn current_row(&self) -> Option<usize> {
        let marker = self.scroll + self.view_h_pt() * 0.2;
        let mut found = None;
        for (i, item) in self.sidebar.items().iter().enumerate() {
            if let Some(Target::Page(page, y)) = &item.target {
                match self.tops.get(*page) {
                    Some(top) if top + f64::from(*y) <= marker => found = Some(i),
                    Some(_) => break,
                    None => {}
                }
            }
        }
        found.and_then(|i| self.sidebar.row_of_item(i))
    }

    fn refresh_sidebar(&mut self) {
        if !self.sidebar_open {
            return;
        }
        let (w, h) = (self.sidebar_w() as u32, self.size.1);
        if w == 0 || h == 0 {
            return;
        }
        let current = self.current_row();
        let old_current = self.sidebar_key.and_then(|k| k.3);
        if current != old_current {
            if let Some(row) = current {
                self.sidebar.reveal(row, f64::from(h), self.dpr);
            }
        }
        let key = (w, h, self.sidebar_hover, current, self.sidebar.scroll.to_bits(), self.sidebar_ver);
        if self.sidebar_key == Some(key) {
            return;
        }
        let Some(gpu) = &self.gpu else { return };
        let px = self.sidebar.render(&mut self.ui, w as usize, h as usize, self.dpr, self.sidebar_hover, current);
        self.sidebar_tex = Some(Arc::new(gpu.upload(w, h, &px)));
        self.sidebar_key = Some(key);
    }

    // ------------------------------------------------------------ position memory

    fn current_state(&self) -> Saved {
        Saved { scroll: self.scroll, zoom: self.scale / self.dpr, fit: self.fit, sidebar: self.sidebar_open }
    }

    /// Save where the reader is, at most every two seconds unless `force` is set.
    fn save_state(&mut self, force: bool) {
        if !self.fitted || self.sizes.is_empty() {
            return;
        }
        let now = self.current_state();
        if self.last_saved == Some(now) || (!force && self.last_save.elapsed().as_secs_f64() < 2.0) {
            return;
        }
        state::save(&self.state_key, now);
        self.last_saved = Some(now);
        self.last_save = Instant::now();
    }

    // ------------------------------------------------------------ drawing

    fn update_overlays(&mut self) {
        let max_w = (self.view_w() - 24.0 * self.dpr).max(100.0);
        let dpr = self.dpr;

        let banner = self.banner_text.as_ref().map(|t| {
            let mut lines = vec!["Compile error".to_owned()];
            lines.extend(t.lines().take(4).map(str::to_owned));
            lines
        });
        let prompt = self.prompt_lines();
        let tip = if self.dragging || self.left_down || (self.sidebar_open && self.cursor.0 < self.sidebar_w()) {
            None
        } else {
            self.link_at(self.cursor.0, self.cursor.1).map(|l| self.tip_lines(l))
        };

        let Some(gpu) = &self.gpu else { return };
        if self.mode == Mode::Help {
            let key = format!("help|{dpr}|{max_w}");
            if self.help_view.as_ref().is_none_or(|o| o.key != key) {
                let bitmap = help::render(&mut self.ui, dpr, max_w);
                let texture = Arc::new(gpu.upload(bitmap.w as u32, bitmap.h as u32, &bitmap.rgba));
                self.help_view = Some(Overlay { key, texture, w: bitmap.w, h: bitmap.h });
            }
        }
        match &self.picker {
            Some(p) => {
                let key = p.key(dpr, max_w);
                if self.picker_view.as_ref().is_none_or(|o| o.key != key) {
                    let bitmap = p.render(&mut self.ui, self.sidebar.items(), dpr, max_w);
                    let texture = Arc::new(gpu.upload(bitmap.w as u32, bitmap.h as u32, &bitmap.rgba));
                    self.picker_view = Some(Overlay { key, texture, w: bitmap.w, h: bitmap.h });
                }
            }
            None => self.picker_view = None,
        }
        sync(&mut self.banner, banner, gpu, &mut self.ui, dpr, max_w, BANNER_COLORS);
        sync(&mut self.prompt, prompt, gpu, &mut self.ui, dpr, max_w, PROMPT_COLORS);
        sync(&mut self.tip, tip, gpu, &mut self.ui, dpr, 520.0 * dpr, TIP_COLORS);
    }

    fn highlight(&self, page: usize, r: [f32; 4], tint: [f32; 4]) -> Quad {
        let [x, y, ..] = self.page_rect(page);
        let s = self.scale as f32;
        Quad {
            rect: [x as f32 + r[0] * s, y as f32 + r[1] * s, (r[2] - r[0]) * s, (r[3] - r[1]) * s],
            texture: None,
            tint,
        }
    }

    fn build_quads(&mut self) -> Vec<Quad> {
        let vis = self.visible();
        let mut quads: Vec<Quad> = Vec::new();
        for i in vis.clone() {
            let [x, y, w, h] = self.page_rect(i);
            quads.push(match self.cache.get(&i) {
                // A current bitmap maps one texel to one pixel.
                Some(e) if self.fresh(i) => {
                    let (tw, th) = e.texture.size;
                    let tx = x + (w - f64::from(tw)) / 2.0;
                    Quad {
                        rect: [tx.round() as f32, y.round() as f32, tw as f32, th as f32],
                        texture: Some(e.texture.clone()),
                        tint: WHITE,
                    }
                }
                other => Quad {
                    rect: [x as f32, y as f32, w as f32, h as f32],
                    texture: other.map(|e| e.texture.clone()),
                    tint: WHITE,
                },
            });
        }
        // Search matches and the selection.
        let budget = gpu::MAX_QUADS - 8;
        for (n, m) in self.matches.iter().enumerate() {
            if !vis.contains(&m.page) {
                continue;
            }
            let tint = if Some(n) == self.current_match { CURRENT_TINT } else { MATCH_TINT };
            for r in self.texts[m.page].line_rects(m.start, m.end) {
                if quads.len() < budget {
                    quads.push(self.highlight(m.page, r, tint));
                }
            }
        }
        if let Some((a, b)) = self.selection {
            let (a, b) = if a <= b { (a, b) } else { (b, a) };
            for page in a.0.max(vis.start)..=b.0.min(vis.end.saturating_sub(1)) {
                let Some(t) = self.texts.get(page) else { continue };
                let start = if page == a.0 { a.1 } else { 0 };
                let end = if page == b.0 { b.1 + 1 } else { t.chars.len() };
                for r in t.line_rects(start, end) {
                    if quads.len() < budget {
                        quads.push(self.highlight(page, r, SELECT_TINT));
                    }
                }
            }
        }
        // Sidebar, then the overlays.
        if self.sidebar_open {
            quads.push(Quad {
                rect: [0.0, 0.0, self.sidebar_w() as f32, self.size.1 as f32],
                texture: self.sidebar_tex.clone(),
                tint: WHITE,
            });
        }
        let margin = (12.0 * self.dpr) as f32;
        let left = self.sidebar_w() as f32 + margin;
        if let Some(o) = &self.banner {
            quads.push(Quad { rect: [left, margin, o.w as f32, o.h as f32], texture: Some(o.texture.clone()), tint: WHITE });
        }
        if let Some(o) = &self.prompt {
            let y = self.size.1 as f32 - margin - o.h as f32;
            quads.push(Quad { rect: [left, y, o.w as f32, o.h as f32], texture: Some(o.texture.clone()), tint: WHITE });
        }
        for hint in &self.hints {
            if !hint.label.starts_with(&self.hint_typed) {
                continue;
            }
            let Some(l) = self.links.get(hint.page).and_then(|l| l.get(hint.link)) else { continue };
            let [px, py, ..] = self.page_rect(hint.page);
            let x = (px + f64::from(l.rect[0]) * self.scale).max(self.sidebar_w());
            let y = py + f64::from(l.rect[1]) * self.scale;
            if x > f64::from(self.size.0) || y + (hint.h as f64) < 0.0 || y > f64::from(self.size.1) {
                continue;
            }
            quads.push(Quad {
                rect: [x as f32, y as f32, hint.w as f32, hint.h as f32],
                texture: Some(hint.texture.clone()),
                tint: WHITE,
            });
        }
        if let Some(o) = self.help_view.as_ref().filter(|_| self.mode == Mode::Help) {
            let x = self.sidebar_w() as f32 + (self.view_w() as f32 - o.w as f32) / 2.0;
            let y = ((self.size.1 as f32 - o.h as f32) / 2.0).max(0.0);
            quads.push(Quad { rect: [x, y, o.w as f32, o.h as f32], texture: Some(o.texture.clone()), tint: WHITE });
        }
        if let Some(o) = &self.picker_view {
            let x = self.sidebar_w() as f32 + (self.view_w() as f32 - o.w as f32) / 2.0;
            let y = self.size.1 as f32 * 0.12;
            quads.push(Quad { rect: [x, y, o.w as f32, o.h as f32], texture: Some(o.texture.clone()), tint: WHITE });
        }
        if let Some(o) = &self.tip {
            let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
            let x = (self.cursor.0 + 14.0 * self.dpr).min(w - o.w as f64).max(0.0);
            let y = if self.cursor.1 + 28.0 * self.dpr + o.h as f64 > h {
                self.cursor.1 - 12.0 * self.dpr - o.h as f64
            } else {
                self.cursor.1 + 22.0 * self.dpr
            };
            quads.push(Quad {
                rect: [x as f32, y.max(0.0) as f32, o.w as f32, o.h as f32],
                texture: Some(o.texture.clone()),
                tint: WHITE,
            });
        }
        quads
    }

    fn redraw(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64().min(0.05);
        self.last_frame = now;
        if let Some(t) = self.target {
            let max = (self.total - self.view_h_pt()).max(0.0);
            let t = t.clamp(0.0, max);
            let k = 1.0 - (-dt * 22.0).exp();
            self.scroll += (t - self.scroll) * k;
            if (t - self.scroll).abs() * self.scale < 0.5 {
                self.scroll = t;
                self.target = None;
            } else {
                self.target = Some(t);
            }
            self.request_pages();
        }
        if self.size.0 == 0 || self.size.1 == 0 {
            return;
        }
        self.refresh_sidebar();
        self.update_overlays();
        let quads = self.build_quads();

        let (Some(gpu), Some(window)) = (self.gpu.as_mut(), self.window.clone()) else { return };
        if let Frame::Retry = gpu.draw(&quads, BACKGROUND, &window) {
            self.redraw_soon();
        }

        let title = format!("{} — {}/{}", self.name, self.current_page() + 1, self.sizes.len());
        if title != self.title {
            window.set_title(&title);
            self.title = title;
        }
        if self.target.is_some() {
            self.redraw_soon();
        }
        self.save_state(false);
    }

    // ------------------------------------------------------------ input

    fn click(&mut self) {
        if self.sidebar_open && self.cursor.0 < self.sidebar_w() {
            let Some(row) = self.sidebar_hover else { return };
            match self.sidebar.click(row, self.cursor.0, self.dpr) {
                Some(Click::Fold) => {
                    self.sidebar_ver += 1;
                    self.redraw_soon();
                }
                Some(Click::Go(t)) => self.follow(t),
                None => {}
            }
        } else if let Some(t) = self.link_at(self.cursor.0, self.cursor.1).map(|l| l.target.clone()) {
            self.follow(t);
        }
    }

    fn key(&mut self, el: &ActiveEventLoop, event: &winit::event::KeyEvent) {
        if self.mode != Mode::Normal {
            self.prompt_key(event);
            return;
        }
        self.status = None;
        let cmd = self.mods.super_key() || self.mods.control_key();
        let was_g = std::mem::take(&mut self.pending_g);
        let page = f64::from(self.size.1) * 0.9;
        let line = 80.0 * self.dpr;
        match &event.logical_key {
            Key::Named(NamedKey::ArrowDown) => self.step(true, line),
            Key::Named(NamedKey::ArrowUp) => self.step(false, line),
            Key::Named(NamedKey::Space) if self.mods.shift_key() => self.scroll_by_px(-page),
            Key::Named(NamedKey::PageDown | NamedKey::Space) => self.scroll_by_px(page),
            Key::Named(NamedKey::PageUp) => self.scroll_by_px(-page),
            Key::Named(NamedKey::Home) => self.scroll_to_page(0),
            Key::Named(NamedKey::End) => self.target = Some(self.total),
            Key::Named(NamedKey::Backspace) => self.go_back(),
            Key::Named(NamedKey::Escape) => self.clear_marks(),
            Key::Character(c) => match (c.as_str(), cmd) {
                ("c", true) | ("y", false) => self.copy_selection(),
                ("f", true) | ("/", false) => self.open_prompt(Mode::Search),
                (":", false) => self.open_prompt(Mode::Goto),
                ("n", false) => self.step_match(true),
                ("N", false) => self.step_match(false),
                ("j", false) => self.step(true, line),
                ("k", false) => self.step(false, line),
                ("d", _) if !self.mods.super_key() => self.scroll_by_px(page / 2.0),
                ("u", _) if !self.mods.super_key() => self.scroll_by_px(-page / 2.0),
                ("b", false) | ("[", true) => self.go_back(),
                ("g", false) if was_g => self.scroll_to_page(0),
                ("g", false) => self.pending_g = true,
                ("t", false) | ("p", true) => self.open_picker(),
                ("f", false) => self.enter_hints(),
                ("?", false) => {
                    self.mode = Mode::Help;
                    self.redraw_soon();
                }
                ("G", false) => self.target = Some(self.total),
                ("+" | "=", _) => self.zoom_by(1.1),
                ("-", _) => self.zoom_by(1.0 / 1.1),
                ("a", false) => self.fit_page(),
                ("s", false) => self.toggle_spread(),
                ("P", false) => self.print(),
                ("R", false) => self.reveal(),
                ("0", false) => {
                    self.fit_width();
                    self.changed();
                }
                ("o", false) => {
                    self.sidebar_open = !self.sidebar_open;
                    self.refit();
                    self.update_pointer();
                    self.changed();
                }
                ("q", false) => el.exit(),
                _ => {}
            },
            _ => {}
        }
        self.redraw_soon();
    }
}

/// Keep an overlay in step with its lines: drop it, keep it, or draw it again.
fn sync(
    slot: &mut Option<Overlay>,
    lines: Option<Vec<String>>,
    gpu: &Gpu,
    tr: &mut TextRenderer,
    dpr: f64,
    max_w: f64,
    colors: (Rgb, Rgb, Rgb),
) {
    let Some(lines) = lines else {
        *slot = None;
        return;
    };
    let key = format!("{}|{}|{}", lines.join("\n"), dpr, max_w);
    if slot.as_ref().is_some_and(|o| o.key == key) {
        return;
    }
    let bitmap = ui::label(tr, &lines, dpr, max_w, colors.0, colors.1, colors.2);
    let texture = Arc::new(gpu.upload(bitmap.w as u32, bitmap.h as u32, &bitmap.rgba));
    *slot = Some(Overlay { key, texture, w: bitmap.w, h: bitmap.h });
}

impl ApplicationHandler<Ev> for App {
    /// The back button of a mouse (button 3).
    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::Button { button, state } = event {
            if button == 3 && state == ElementState::Pressed && self.mode == Mode::Normal {
                self.go_back();
                self.redraw_soon();
            }
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if let (Some(win), true) = (&self.window, self.dpr > 0.0 && self.size.0 > 0) {
            let place = win.current_monitor().zip(win.outer_position().ok()).and_then(|(m, pos)| {
                let o = m.position();
                Some(((pos.x - o.x, pos.y - o.y), m.name()?))
            });
            let size = (f64::from(self.size.0) / self.dpr, f64::from(self.size.1) / self.dpr);
            state::save_window(&state::WindowState { size, place });
        }
        self.save_state(true);
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let saved = state::load_window();
        let (w, h) = saved.as_ref().map_or((900.0, 1100.0), |s| s.size);
        let mut attrs = Window::default_attributes().with_title(&self.name).with_inner_size(LogicalSize::new(w, h));
        let mut target = None;
        // Put the window back on its monitor. If that monitor is gone, let the system choose.
        if let Some(((x, y), name)) = saved.and_then(|s| s.place) {
            if std::env::var_os("LIVEPDF_DEBUG").is_some() {
                for m in el.available_monitors() {
                    eprintln!("monitor {:?} pos {:?} size {:?}; want {name:?} at {x},{y}", m.name(), m.position(), m.size());
                }
            }
            let monitor = el.available_monitors().find(|m| m.name().as_deref() == Some(name.as_str()));
            if let Some(m) = monitor {
                let (p, size) = (m.position(), m.size());
                if x >= 0 && y >= 0 && x < size.width as i32 && y < size.height as i32 {
                    // Use logical units: winit converts physical units with the scale of the main monitor.
                    let k = m.scale_factor();
                    let (lx, ly) = (f64::from(p.x + x) / k, f64::from(p.y + y) / k);
                    let at = winit::dpi::LogicalPosition::new(lx, ly);
                    attrs = attrs.with_position(at);
                    target = Some(at);
                }
            }
        }
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        // Set the place again: some systems ignore the position given at creation.
        if let Some(at) = target {
            window.set_outer_position(at);
        }
        if std::env::var_os("LIVEPDF_DEBUG").is_some() {
            eprintln!("target {target:?}, window now at {:?} on {:?}", window.outer_position(), window.current_monitor().and_then(|m| m.name()));
        }
        self.dpr = window.scale_factor();
        let s = window.inner_size();
        self.size = (s.width, s.height);
        self.gpu = Some(Gpu::new(window.clone()));
        self.window = Some(window);
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, ev: Ev) {
        match ev {
            Ev::Back => {
                if self.mode == Mode::Normal {
                    self.go_back();
                    self.redraw_soon();
                }
            }
            Ev::Doc { epoch, sizes, links, outline, text } => {
                self.epoch = epoch;
                self.sizes = sizes;
                self.links = links;
                self.texts = text;
                self.sidebar.set_items(outline);
                self.sidebar.scroll_by(0.0, f64::from(self.size.1), self.dpr);
                self.sidebar_ver += 1;
                self.selection = None;
                self.anchor = None;
                self.layout();
                if !self.fitted {
                    self.fitted = true;
                    match self.restore.take() {
                        Some(r) => {
                            self.sidebar_open = r.sidebar;
                            if r.fit {
                                self.fit_width();
                            } else {
                                self.set_scale(r.zoom * self.dpr);
                                self.fit = false;
                            }
                            self.scroll = r.scroll;
                            self.clamp();
                        }
                        None => self.fit_width(),
                    }
                }
                if !self.matches.is_empty() {
                    let current = self.current_match;
                    self.matches = text::search(&self.texts, &self.input);
                    self.current_match = current.filter(|&i| i < self.matches.len());
                }
                // Keep the old bitmaps on screen until new ones arrive.
                self.sent = (0, 0, Vec::new());
                self.changed();
            }
            Ev::Page { epoch, idx, scale, w, h, rgba } => {
                if epoch == self.epoch {
                    if let Some(gpu) = &self.gpu {
                        let texture = Arc::new(gpu.upload(w, h, &rgba));
                        self.cache.insert(idx, Entry { epoch, scale: scale.to_bits(), texture });
                        self.redraw_soon();
                    }
                }
            }
            Ev::Compile(error) => {
                self.banner_text = error;
                self.redraw_soon();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                self.size = (s.width, s.height);
                if let Some(gpu) = &mut self.gpu {
                    gpu.resize(s.width, s.height);
                }
                self.refit();
                self.changed();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale *= scale_factor / self.dpr;
                self.dpr = scale_factor;
                self.changed();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::PinchGesture { delta, .. } => self.zoom_by((delta * 1.5).exp()),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x, position.y);
                if self.left_down {
                    if let Some(p) = self.press {
                        if (p.0 - position.x).abs() > 4.0 || (p.1 - position.y).abs() > 4.0 {
                            self.dragging = true;
                        }
                    }
                    if self.dragging {
                        if let (Some(anchor), Some(head)) = (self.anchor, self.char_near(position.x, position.y)) {
                            self.selection = Some((anchor, head));
                        }
                    }
                }
                self.update_pointer();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => match state {
                ElementState::Pressed => {
                    self.left_down = true;
                    self.dragging = false;
                    self.press = Some(self.cursor);
                    self.selection = None;
                    self.anchor = self.char_near(self.cursor.0, self.cursor.1);
                    self.status = None;
                    // A second or third click in the same place, soon after the last one.
                    let again = self.last_click.is_some_and(|(t, p)| {
                        t.elapsed().as_millis() < 400 && (p.0 - self.cursor.0).abs() < 5.0 && (p.1 - self.cursor.1).abs() < 5.0
                    });
                    self.click_count = if again { self.click_count % 3 + 1 } else { 1 };
                    self.last_click = Some((Instant::now(), self.cursor));
                    if self.click_count >= 2 && !self.select_by_clicks() {
                        self.click_count = 1;
                    }
                    self.redraw_soon();
                }
                ElementState::Released => {
                    self.left_down = false;
                    self.press = None;
                    if !self.dragging && self.click_count <= 1 {
                        self.click();
                    }
                    self.dragging = false;
                    self.update_pointer();
                }
            },
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        (f64::from(x) * 50.0 * self.dpr, f64::from(y) * 50.0 * self.dpr)
                    }
                    MouseScrollDelta::PixelDelta(p) => (p.x, p.y),
                };
                if self.sidebar_open && self.cursor.0 < self.sidebar_w() {
                    self.sidebar.scroll_by(dy, f64::from(self.size.1), self.dpr);
                    self.update_pointer();
                } else if self.mods.super_key() || self.mods.control_key() {
                    self.zoom_by((dy * 0.004).exp());
                } else {
                    self.target = None;
                    self.scroll -= dy / self.scale;
                    self.scroll_x -= dx;
                    self.changed();
                    self.update_pointer();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => self.key(el, &event),
            _ => {}
        }
    }
}

#[cfg(target_os = "macos")]
fn print_file(path: &str) -> Result<bool, String> {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::NSPrintInfo;
    use objc2_foundation::{NSString, NSURL};
    use objc2_pdf_kit::{PDFDocument, PDFPrintScalingMode};

    let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let doc = unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &url) }.ok_or("cannot read the PDF")?;
    let info = NSPrintInfo::sharedPrintInfo();
    // This call blocks while the print dialog is open.
    let op = unsafe {
        doc.printOperationForPrintInfo_scalingMode_autoRotate(Some(&info), PDFPrintScalingMode::PageScaleToFit, true, mtm)
    }
    .ok_or("cannot start printing")?;
    // This is false when the user cancels or the print fails.
    Ok(op.runOperation())
}

#[cfg(not(target_os = "macos"))]
fn print_file(path: &str) -> Result<bool, String> {
    let out = std::process::Command::new("lp").arg(path).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(true)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("").to_owned())
    }
}
