//! A small PDF viewer. hayro rasterizes pages on a worker thread, wgpu draws
//! them, and notify reloads the file when it changes.

mod app;
#[cfg(target_os = "macos")]
mod back;
mod gpu;
mod help;
mod links;
mod picker;
mod sidebar;
mod state;
mod text;
mod typst;
mod ui;
mod worker;

use std::{path::PathBuf, sync::mpsc, thread};

use winit::event_loop::{ControlFlow, EventLoop};

const USAGE: &str = "usage: livepdf <file.pdf> [--typst <main.typ> [-- <typst watch options>]]

With --typst, livepdf runs `typst watch` for you and shows its errors.";

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next().map(PathBuf::from).filter(|p| p.as_os_str() != "--help") else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let mut source = None;
    let mut extra = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--typst" {
            source = args.next().map(PathBuf::from);
            if source.is_none() {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
        } else if arg == "--" {
            extra = args.by_ref().map(|a| a.to_string_lossy().into_owned()).collect();
        } else {
            eprintln!("unknown option {}\n{USAGE}", arg.to_string_lossy());
            std::process::exit(2);
        }
    }
    let state_path = path.clone();
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());

    let event_loop = EventLoop::<worker::Ev>::with_user_event().build().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();

    // Keep the compiler alive until the viewer exits.
    let _compiler = source.map(|source| {
        typst::start(&source, &path, &extra, proxy.clone()).unwrap_or_else(|e| {
            eprintln!("cannot run typst: {e}");
            std::process::exit(1);
        })
    });

    let (tx, rx) = mpsc::channel();
    let _watcher = worker::watch(&path, tx.clone()).expect("watch file");
    #[cfg(target_os = "macos")]
    back::install(proxy.clone());
    thread::spawn(move || worker::worker(path, rx, proxy));

    event_loop.run_app(&mut app::App::new(name, tx, state::key(&state_path))).expect("run");
}
