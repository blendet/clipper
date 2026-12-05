//! Tiny file logger: %LOCALAPPDATA%\Clipper\recorder.log (rotated at 2 MB).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::Mutex;

struct FileLogger {
    file: Mutex<File>,
}

impl log::Log for FileLogger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info || m.target().starts_with("clipper")
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) || r.target().starts_with("wasapi") && r.level() > log::Level::Warn {
            return;
        }
        let line = format!("{} {:5} {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"), r.level(), r.args());
        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(line.as_bytes());
        }
        #[cfg(debug_assertions)]
        eprint!("{line}");
    }
    fn flush(&self) {}
}

pub fn init() {
    let path = clipper_common::paths::log_file("recorder");
    let _ = std::fs::create_dir_all(clipper_common::paths::data_dir());
    if std::fs::metadata(&path).map(|m| m.len() > 2_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = log::set_logger(Box::leak(Box::new(FileLogger { file: Mutex::new(file) })));
        log::set_max_level(log::LevelFilter::Debug);
    }
}
