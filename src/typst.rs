//! Run `typst watch` and report compile errors.

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

use winit::event_loop::EventLoopProxy;

use crate::worker::Ev;

/// Stops the compiler when the viewer exits, also after Ctrl-C or a TERM signal.
#[derive(Clone)]
pub struct Compiler(Arc<Mutex<Child>>);

impl Compiler {
    pub fn stop(&self) {
        if let Ok(mut child) = self.0.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Compiler {
    fn drop(&mut self) {
        // The signal handler holds a second copy, so stop only when this is the viewer's own.
        if Arc::strong_count(&self.0) <= 2 {
            self.stop();
        }
    }
}

/// Start `typst watch source output`. Its status lines become `Ev::Compile`.
pub fn start(source: &Path, output: &Path, extra: &[String], proxy: EventLoopProxy<Ev>) -> std::io::Result<Compiler> {
    let mut child = Command::new("typst")
        .args(["watch", "--diagnostic-format", "short"])
        .args(extra)
        .arg(source)
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let stderr = child.stderr.take().expect("piped stderr");
    thread::spawn(move || {
        let lines = BufReader::new(stderr).lines().map_while(Result::ok);
        parse(lines, |status| proxy.send_event(Ev::Compile(status)).is_ok());
    });
    let compiler = Compiler(Arc::new(Mutex::new(child)));
    let for_signal = compiler.clone();
    let _ = ctrlc::set_handler(move || {
        for_signal.stop();
        std::process::exit(130);
    });
    Ok(compiler)
}

/// Read the status lines of `typst watch`. `emit` gets the error text, or `None` after a good
/// compile. It returns `false` to stop.
fn parse(lines: impl Iterator<Item = String>, mut emit: impl FnMut(Option<String>) -> bool) {
    let mut errors: Option<Vec<String>> = None;
    for line in lines {
        let line = line.trim_end().to_owned();
        if line.contains("compiled with errors") {
            errors = Some(Vec::new());
        } else if line.contains("compiled successfully") || line.contains("compiled with warnings") {
            errors = None;
            if !emit(None) {
                return;
            }
        } else if line.starts_with("watching ") {
            // Typst prints this before every compile, so the errors are complete.
            if let Some(e) = errors.take() {
                if !e.is_empty() && !emit(Some(e.join("\n"))) {
                    return;
                }
            }
        } else if line.is_empty() || line.starts_with("writing to ") || line.contains("compiling ...") {
        } else if let Some(e) = &mut errors {
            e.push(line);
        }
    }
    // Typst ended. Show what it printed last.
    if let Some(e) = errors {
        emit(Some(e.join("\n")));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_typst_output() {
        let out = "watching a.typ\nwriting to a.pdf\n\n[14:49:38] compiled successfully in 16 ms\n\nwatching a.typ\nwriting to a.pdf\n\n[14:49:40] compiling ...\n\nwatching a.typ\nwriting to a.pdf\n\n[14:49:40] compiled with errors\n\na.typ:2:1: error: unknown variable: oops\nwatching a.typ\nwriting to a.pdf\n\n[14:49:42] compiled successfully in 5 ms\n";
        let mut seen = Vec::new();
        super::parse(out.lines().map(str::to_owned), |s| {
            seen.push(s);
            true
        });
        assert_eq!(seen, vec![None, Some("a.typ:2:1: error: unknown variable: oops".to_owned()), None]);
    }
}
