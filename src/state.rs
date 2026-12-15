//! Where you were in each PDF. One line per file in a small text file.

use std::path::{Path, PathBuf};

const MAX_FILES: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Saved {
    /// Top of the viewport, in points.
    pub scroll: f64,
    /// Points to logical pixels. Not used when `fit` is set.
    pub zoom: f64,
    pub fit: bool,
    pub sidebar: bool,
}

fn state_file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let dir = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/livepdf")
    } else {
        std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/state")).join("livepdf")
    };
    Some(dir.join("positions.tsv"))
}

fn window_file() -> Option<PathBuf> {
    Some(state_file()?.with_file_name("window.txt"))
}

/// Window size and place. The place is relative to the top-left corner of a named monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowState {
    /// Size in logical pixels.
    pub size: (f64, f64),
    /// Offset from the monitor corner in physical pixels, and the monitor name.
    pub place: Option<((i32, i32), String)>,
}

pub fn load_window() -> Option<WindowState> {
    parse_window(&std::fs::read_to_string(window_file()?).ok()?)
}

fn parse_window(text: &str) -> Option<WindowState> {
    let mut f = text.trim_end().splitn(5, ' ');
    let (w, h): (f64, f64) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
    if !(w.is_finite() && h.is_finite() && w >= 200.0 && h >= 200.0) {
        return None;
    }
    let place = (|| Some(((f.next()?.parse().ok()?, f.next()?.parse().ok()?), f.next()?.to_owned())))();
    Some(WindowState { size: (w, h), place })
}

pub fn save_window(state: &WindowState) {
    let Some(file) = window_file() else { return };
    let mut text = format!("{} {}", state.size.0, state.size.1);
    if let Some(((x, y), name)) = &state.place {
        text.push_str(&format!(" {x} {y} {name}"));
    }
    let _ = std::fs::write(file, text + "\n");
}

/// The key for a PDF: its full path, so that two files with one name stay apart.
pub fn key(path: &Path) -> String {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned()
}

fn parse(line: &str) -> Option<(String, Saved)> {
    let mut f = line.split('\t');
    let key = f.next()?.to_owned();
    let saved = Saved {
        scroll: f.next()?.parse().ok()?,
        zoom: f.next()?.parse().ok()?,
        fit: f.next()? == "1",
        sidebar: f.next()? == "1",
    };
    (saved.scroll.is_finite() && saved.zoom.is_finite()).then_some((key, saved))
}

pub fn load(key: &str) -> Option<Saved> {
    let text = std::fs::read_to_string(state_file()?).ok()?;
    text.lines().filter_map(parse).find(|(k, _)| k == key).map(|(_, s)| s)
}

pub fn save(key: &str, saved: Saved) {
    let Some(file) = state_file() else { return };
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let mut entries: Vec<(String, Saved)> = old.lines().filter_map(parse).filter(|(k, _)| k != key).collect();
    entries.push((key.to_owned(), saved));
    let skip = entries.len().saturating_sub(MAX_FILES);
    let text: String = entries
        .iter()
        .skip(skip)
        .map(|(k, s)| format!("{k}\t{}\t{}\t{}\t{}\n", s.scroll, s.zoom, u8::from(s.fit), u8::from(s.sidebar)))
        .collect();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Write a new file and rename it, so that a crash never leaves half a file.
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_round_trip() {
        let s = Saved { scroll: 1234.5, zoom: 1.25, fit: false, sidebar: true };
        let line = format!("/a b/c.pdf\t{}\t{}\t{}\t{}", s.scroll, s.zoom, u8::from(s.fit), u8::from(s.sidebar));
        assert_eq!(parse(&line), Some(("/a b/c.pdf".to_owned(), s)));
        assert_eq!(parse("junk"), None);
    }

    #[test]
    fn window_round_trip() {
        let w = parse_window("900 1100 -20 35 Built-in Retina Display\n").unwrap();
        assert_eq!(w.place, Some(((-20, 35), "Built-in Retina Display".to_owned())));
        assert_eq!(parse_window("900 1100\n").unwrap().place, None);
        assert_eq!(parse_window("5 5 0 0 x"), None);
    }
}
