//! Background work: load and render the PDF, and watch the file.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings,
    hayro_syntax::Pdf, render, vello_cpu::color::palette::css::WHITE,
};
use notify::{EventKind, RecursiveMode, Watcher};
use winit::event_loop::EventLoopProxy;

use crate::links::{self, Link, OutlineItem};
use crate::text::{self, PageText};

pub enum Req {
    Reload,
    Want { epoch: u64, scale: f32, pages: Vec<usize> },
}

pub enum Ev {
    /// The user asked to go back, with a gesture.
    Back,
    Doc {
        epoch: u64,
        sizes: Vec<(f32, f32)>,
        links: Vec<Vec<Link>>,
        outline: Vec<OutlineItem>,
        text: Vec<PageText>,
    },
    /// The result of the last Typst compile: the error text, or `None` when it worked.
    Compile(Option<String>),
    Page { epoch: u64, idx: usize, scale: f32, w: u32, h: u32, rgba: Vec<u8> },
}

fn debug(args: std::fmt::Arguments) {
    if std::env::var_os("LIVEPDF_DEBUG").is_some() {
        eprintln!("{args}");
    }
}

fn load(path: &Path) -> Option<Pdf> {
    let data = std::fs::read(path).ok()?;
    // A file that is still being written has no end marker yet.
    let tail = &data[data.len().saturating_sub(1024)..];
    tail.windows(5).any(|w| w == b"%%EOF").then_some(())?;
    Pdf::new(data).ok()
}

/// Typst can still be writing the file, so retry for a short time.
fn load_retry(path: &Path) -> Option<Pdf> {
    for _ in 0..300 {
        if let Some(pdf) = load(path) {
            return Some(pdf);
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

pub fn worker(path: PathBuf, rx: mpsc::Receiver<Req>, proxy: EventLoopProxy<Ev>) {
    let mut pdf = loop {
        if let Some(pdf) = load(&path) {
            break pdf;
        }
        thread::sleep(Duration::from_millis(200));
        while rx.try_recv().is_ok() {}
    };
    let interpreter = InterpreterSettings::default();
    let mut epoch = 0;

    loop {
        epoch += 1;
        pdf = {
            let pages = pdf.pages();
            let sizes = pages.iter().map(|p| p.render_dimensions()).collect();
            let links = links::extract(&pdf, &pages[..]);
            let outline = links::outline(&pdf, &pages[..]);
            let text = text::extract(&pages[..]);
            if proxy.send_event(Ev::Doc { epoch, sizes, links, outline, text }).is_err() {
                return;
            }
            let cache = RenderCache::new();
            let mut want: Vec<usize> = Vec::new();
            let mut scale = 1.0f32;
            let mut done: HashSet<usize> = HashSet::new();

            loop {
                let job = want.iter().copied().find(|i| !done.contains(i));
                let msg = if job.is_some() {
                    match rx.try_recv() {
                        Ok(m) => Some(m),
                        Err(mpsc::TryRecvError::Empty) => None,
                        Err(mpsc::TryRecvError::Disconnected) => return,
                    }
                } else {
                    match rx.recv() {
                        Ok(m) => Some(m),
                        Err(_) => return,
                    }
                };
                match msg {
                    Some(Req::Reload) => {
                        let t = Instant::now();
                        match load_retry(&path) {
                            Some(new) => {
                                debug(format_args!("parse {:?}", t.elapsed()));
                                break new;
                            }
                            None => continue,
                        }
                    }
                    Some(Req::Want { epoch: e, scale: s, pages: p }) => {
                        if e == epoch {
                            if s != scale {
                                done.clear();
                            }
                            scale = s;
                            want = p;
                        }
                        continue;
                    }
                    None => {}
                }
                let Some(i) = job else { continue };
                done.insert(i);
                let Some(page) = pages.get(i) else { continue };
                let t = Instant::now();
                let pixmap = render(
                    page,
                    &cache,
                    &interpreter,
                    &RenderSettings::default(),
                    &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE },
                );
                debug(format_args!("render page {i} at {scale:.2}: {:?}", t.elapsed()));
                let ev = Ev::Page {
                    epoch,
                    idx: i,
                    scale,
                    w: pixmap.width().into(),
                    h: pixmap.height().into(),
                    rgba: pixmap.data_as_u8_slice().to_vec(),
                };
                if proxy.send_event(ev).is_err() {
                    return;
                }
            }
        };
    }
}

/// Send `Req::Reload` once the file has been quiet for a moment.
pub fn watch(path: &Path, tx: mpsc::Sender<Req>) -> notify::Result<notify::RecommendedWatcher> {
    let name = path.file_name().map(ToOwned::to_owned);
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let (etx, erx) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(e) = res {
            let relevant = !matches!(e.kind, EventKind::Access(_))
                && e.paths.iter().any(|p| p.file_name() == name.as_deref());
            if relevant {
                let _ = etx.send(());
            }
        }
    })?;
    // Watch the directory: Typst may replace the file instead of writing it.
    watcher.watch(dir, RecursiveMode::NonRecursive)?;
    thread::spawn(move || {
        while erx.recv().is_ok() {
            while erx.recv_timeout(Duration::from_millis(10)).is_ok() {}
            if tx.send(Req::Reload).is_err() {
                return;
            }
        }
    });
    Ok(watcher)
}

