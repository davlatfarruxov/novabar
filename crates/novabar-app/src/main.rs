//! NovaBar entry point.
//!
//! Startup order: logging -> single-instance guard -> storage -> settings ->
//! widget registry -> UI -> background runtime -> native window styling ->
//! shell integration -> event loop.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod accounts;
mod cli;
mod controller;
mod geometry;
mod integrations;
mod logging;
mod platform;
mod runtime;
mod themes;
mod update;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Context;
use novabar_core::{AppSettings, WidgetRegistry};
use novabar_storage::Storage;
use novabar_ui::slint::{self, ComponentHandle};
use novabar_ui::DockWindow;

use controller::Controller;

/// Summary of plugin loading for the Settings page.
pub static PLUGIN_STATUS: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn plugins_dir(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("plugins")
}

fn load_plugins(registry: &mut WidgetRegistry, data_dir: &std::path::Path) -> String {
    let (loaded, failed) = novabar_plugins::load_dir(registry, &plugins_dir(data_dir));
    for kind in &loaded {
        tracing::info!(%kind, "plugin loaded");
    }
    for (path, why) in &failed {
        tracing::warn!(plugin = %path.display(), error = %why, "plugin not loaded");
    }
    let mut lines = vec![match loaded.len() {
        0 => "No plugins installed.".to_owned(),
        n => format!("{n} plugin(s) loaded: {}", loaded.join(", ")),
    }];
    lines.extend(failed.iter().map(|(p, why)| {
        format!("Not loaded: {} — {why}", p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default())
    }));
    lines.join("\n")
}

fn data_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("NOVABAR_DATA_DIR") {
        return Ok(PathBuf::from(dir));
    }
    directories::ProjectDirs::from("", "", "NovaBar")
        .map(|p| p.data_local_dir().to_path_buf())
        .context("could not determine a per-user data directory")
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = cli::parse(&args);
    if mode != cli::Mode::Run {
        // Release builds are GUI-subsystem; borrow the launching terminal.
        #[cfg(windows)]
        novabar_windows::attach_parent_console();
    }
    match mode {
        cli::Mode::Run => {}
        cli::Mode::Version => {
            println!("{}", cli::version_line());
            return Ok(());
        }
        cli::Mode::Help => {
            print!("{}", cli::HELP);
            return Ok(());
        }
        cli::Mode::Diagnose => {
            print!("{}", cli::diagnose(&data_dir()?));
            return Ok(());
        }
        cli::Mode::ApplyUpdate(msi) => {
            let dir = data_dir()?;
            logging::init(&dir.join("logs"));
            tracing::info!(msi = %msi.display(), "applying update");
            return update::apply_update(&msi).map_err(|e| {
                tracing::error!(error = %e, "update failed");
                anyhow::anyhow!(e)
            });
        }
        cli::Mode::BadArgs(a) => {
            eprintln!("unknown arguments: {a}\n\n{}", cli::HELP);
            std::process::exit(2);
        }
    }

    let dir = data_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    logging::init(&dir.join("logs"));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), data_dir = %dir.display(), "starting NovaBar");

    #[cfg(windows)]
    let _instance = match platform::SingleInstance::acquire() {
        Some(guard) => guard,
        None => {
            tracing::info!("NovaBar is already running; exiting");
            return Ok(());
        }
    };

    let storage = Storage::open(&dir.join("novabar.db")).context("opening database")?;
    let settings = match storage.get_setting::<AppSettings>(AppSettings::STORAGE_KEY) {
        Ok(Some(s)) => s.sanitized(),
        Ok(None) => AppSettings::default(),
        Err(e) => {
            tracing::warn!(error = %e, "settings unreadable; using defaults");
            AppSettings::default()
        }
    };

    novabar_core::i18n::set_lang(settings.ui_language());

    let mut registry = WidgetRegistry::new();
    novabar_widgets::register_builtin(&mut registry)?;
    let _ = PLUGIN_STATUS.set(load_plugins(&mut registry, &dir));
    let registry = Arc::new(registry);

    let mut storage = storage;
    let mut specs = storage.load_widgets()?;
    if specs.is_empty() {
        specs = novabar_widgets::default_layout();
        storage.save_widgets(&specs)?;
        tracing::info!(count = specs.len(), "created default widget layout");
    }
    let storage = Arc::new(Mutex::new(storage));

    let ui = DockWindow::new().context("creating dock window")?;
    let updates = settings
        .check_updates
        .then(novabar_update::UpdateConfig::from_build)
        .flatten()
        .map(|cfg| (cfg, update::updates_dir(&dir)));
    let updates_configured = updates.is_some();
    let runtime = runtime::spawn(registry.clone(), specs, storage.clone(), ui.as_weak(), updates)?;
    Controller::install(&ui, storage, settings, runtime, registry, updates_configured, dir.clone());

    ui.show().context("showing dock window")?;
    // Runs once the event loop has started and the OS window exists.
    slint::Timer::single_shot(std::time::Duration::ZERO, Controller::attach_native);

    if let Ok(ms) = std::env::var("NOVABAR_EXIT_AFTER_MS") {
        // Used by automated smoke tests: run for a while, then exit cleanly.
        if let Ok(ms) = ms.parse::<u64>() {
            slint::Timer::single_shot(std::time::Duration::from_millis(ms), || {
                let _ = slint::quit_event_loop();
            });
        }
    }
    if std::env::var_os("NOVABAR_START_EXPANDED").is_some() {
        controller::with_controller(|c| c.toggle_expanded());
    }
    if let Ok(page) = std::env::var("NOVABAR_OPEN_GALLERY") {
        controller::with_controller(move |c| c.open_gallery_page(if page == "settings" { 1 } else { 0 }));
    }

    slint::run_event_loop_until_quit().context("event loop")?;
    Controller::shutdown();
    drop(ui);
    tracing::info!("NovaBar exited cleanly");
    Ok(())
}
