//! Log files (Taiga `base/log.cpp`): `<data>/logs/patchouli_<date>.log`.
//!
//! Warnings and errors by default; `--debug` adds debug messages and
//! `--verbose` everything. Debug builds log debug messages too.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Files are rotated at this size.
const MAX_FILE_SIZE: u64 = 10_000_000;

pub fn level_from_args(args: &[String]) -> log::LevelFilter {
    if args.iter().any(|a| a == "--verbose") {
        log::LevelFilter::Trace
    } else if args.iter().any(|a| a == "--debug") || cfg!(debug_assertions) {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Warn
    }
}

struct Logger {
    level: log::LevelFilter,
    folder: PathBuf,
    name: String,
    file: Mutex<Option<(File, u64)>>,
}

impl Logger {
    fn open(&self) -> Option<(File, u64)> {
        // Keep every file: `patchouli_<date>.log`, then `_1`, `_2`… once full.
        for n in 0..1000 {
            let path = if n == 0 {
                self.folder.join(format!("{}.log", self.name))
            } else {
                self.folder.join(format!("{}_{n}.log", self.name))
            };
            let size = path.metadata().map(|m| m.len()).unwrap_or(0);
            if size < MAX_FILE_SIZE {
                let file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .ok()?;
                return Some((file, size));
            }
        }
        None
    }
}

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        let target = metadata.target();
        // Dependencies are noisy below warnings.
        if target.starts_with("fontdb") {
            return metadata.level() <= log::Level::Error;
        }
        let noisy = !target.starts_with("patchouli");
        metadata.level() <= self.level && (!noisy || metadata.level() <= log::Level::Warn)
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "[{}][{}][{}] {}
",
            chrono::Local::now().format("%Y-%m-%d][%H:%M:%S"),
            record.target(),
            record.level(),
            record.args()
        );
        print!("{line}");
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if file.as_ref().is_none_or(|(_, size)| *size >= MAX_FILE_SIZE) {
            *file = self.open();
        }
        if let Some((handle, size)) = file.as_mut()
            && handle.write_all(line.as_bytes()).is_ok()
        {
            *size += line.len() as u64;
        }
    }

    fn flush(&self) {
        if let Some((file, _)) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = file.flush();
        }
    }
}

/// Logs to `<data>/logs/patchouli_<date>.log` and standard output.
pub fn init(data_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let level = level_from_args(&args);
    let logs = data_dir.join("logs");
    std::fs::create_dir_all(&logs)?;
    let date = chrono::Local::now().format("%Y-%m-%d");
    let logger = Logger {
        level,
        folder: logs,
        name: format!("patchouli_{date}"),
        file: Mutex::new(None),
    };
    log::set_boxed_logger(Box::new(logger))?;
    log::set_max_level(level);
    log::info!(
        "Version {} ({})",
        crate::host::VERSION,
        if args.len() > 1 {
            args[1..].join(" ")
        } else {
            "no options".into()
        }
    );
    Ok(())
}

/// Keeps the latest panic report on disk for manual troubleshooting.
pub fn install_panic_hook(directory: std::path::PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if std::fs::create_dir_all(&directory).is_ok() {
            let report = format!(
                "Patchouli {}\n{}\n{panic}\n{}\n",
                env!("CARGO_PKG_VERSION"),
                chrono::Utc::now().to_rfc3339(),
                std::backtrace::Backtrace::force_capture(),
            );
            let _ = std::fs::write(directory.join("panic.log"), report);
        }
        previous(panic);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            level_from_args(&args(&["app", "--verbose"])),
            log::LevelFilter::Trace
        );
        let default = level_from_args(&args(&["app"]));
        if cfg!(debug_assertions) {
            assert_eq!(default, log::LevelFilter::Debug);
        } else {
            assert_eq!(default, log::LevelFilter::Warn);
        }
    }
}
