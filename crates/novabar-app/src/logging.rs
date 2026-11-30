//! Logging to a local file (the release build has no console) and stderr.
//! Logs never leave the machine.

use std::fs::OpenOptions;
use std::path::Path;
use std::sync::Mutex;

use tracing_subscriber::{fmt, prelude::*, EnvFilter};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

pub fn init(log_dir: &Path) {
    let filter = EnvFilter::try_from_env("NOVABAR_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let file = std::fs::create_dir_all(log_dir).ok().and_then(|_| {
        let path = log_dir.join("novabar.log");
        // Simple size cap: start fresh when the previous log grew too large.
        if std::fs::metadata(&path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
            let _ = std::fs::rename(&path, log_dir.join("novabar.old.log"));
        }
        OpenOptions::new().create(true).append(true).open(path).ok()
    });
    let file_layer = file.map(|f| fmt::layer().with_ansi(false).with_writer(Mutex::new(f)));
    let stderr_layer = fmt::layer().with_writer(std::io::stderr);
    let _ = tracing_subscriber::registry().with(filter).with(file_layer).with(stderr_layer).try_init();

    std::panic::set_hook(Box::new(|info| {
        tracing::error!(%info, "panic");
    }));
}
