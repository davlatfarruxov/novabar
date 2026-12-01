//! Command-line flags. The normal launch has none; these exist for support,
//! scripting and the update helper.

use std::path::{Path, PathBuf};

pub const HELP: &str = "\
NovaBar — a native desktop dock

USAGE:
    novabar                     start the dock (normal use)
    novabar --version           print the version
    novabar --diagnose          print diagnostics for bug reports (no secrets)
    novabar --apply-update FILE (internal) install a verified update
    novabar --help              show this help

ENVIRONMENT:
    NOVABAR_LOG        log filter, e.g. debug or novabar=trace
    NOVABAR_DATA_DIR   override the data folder
    SLINT_BACKEND      e.g. winit-software for the CPU renderer
";

#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    Run,
    Version,
    Help,
    Diagnose,
    ApplyUpdate(PathBuf),
    BadArgs(String),
}

pub fn parse(args: &[String]) -> Mode {
    match args {
        [] => Mode::Run,
        [a] if a == "--version" || a == "-V" => Mode::Version,
        [a] if a == "--help" || a == "-h" || a == "/?" => Mode::Help,
        [a] if a == "--diagnose" => Mode::Diagnose,
        [a, path] if a == "--apply-update" => Mode::ApplyUpdate(PathBuf::from(path)),
        other => Mode::BadArgs(other.join(" ")),
    }
}

pub fn version_line() -> String {
    format!("NovaBar {} ({})", env!("CARGO_PKG_VERSION"), env!("NOVABAR_TARGET"))
}

/// Human-readable diagnostics. Never prints credential values — only
/// whether each known credential exists.
pub fn diagnose(data_dir: &Path) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "{}", version_line());
    let _ = writeln!(out, "data dir:   {}", data_dir.display());
    match novabar_storage::Storage::open(&data_dir.join("novabar.db")) {
        Ok(s) => {
            let _ = writeln!(out, "database:   schema v{}", s.schema_version().unwrap_or(-1));
            if let Ok(w) = s.load_widgets() {
                let kinds: Vec<String> = w.iter().map(|w| format!("{}{}", w.kind, if w.visible { "" } else { " (hidden)" })).collect();
                let _ = writeln!(out, "widgets:    {}", kinds.join(", "));
            }
            if let Ok(Some(v)) = s.get_setting::<serde_json::Value>(novabar_core::AppSettings::STORAGE_KEY) {
                let _ = writeln!(out, "settings:   {v}");
            }
        }
        Err(e) => {
            let _ = writeln!(out, "database:   unavailable ({e})");
        }
    }
    for (i, m) in crate::platform::monitors().iter().enumerate() {
        let _ = writeln!(
            out,
            "display {i}:  {}x{} at ({},{}), work area {}x{}, scale {:.2}{}, id {:016x}",
            m.bounds.width(),
            m.bounds.height(),
            m.bounds.left,
            m.bounds.top,
            m.work_area.width(),
            m.work_area.height(),
            m.scale,
            if m.primary { ", primary" } else { "" },
            m.id
        );
    }
    let _ = writeln!(out, "autostart:  {}", crate::platform::autostart_enabled());
    let _ = writeln!(
        out,
        "updates:    {}",
        match novabar_update::UpdateConfig::from_build() {
            Some(c) => format!("enabled, feed host {}", c.feed.host_str().unwrap_or("?")),
            None => "not configured in this build".into(),
        }
    );
    let _ = writeln!(out, "renderer:   {}", std::env::var("SLINT_BACKEND").unwrap_or_else(|_| "default (GPU)".into()));
    let mut names = known_secret_names();
    names.sort();
    names.dedup();
    let creds: Vec<String> = names
        .iter()
        .map(|n| format!("{n}={}", if crate::platform::secret_get(n).is_some() { "set" } else { "not set" }))
        .collect();
    let _ = writeln!(out, "credentials ({}): {}", crate::platform::SECRET_STORE_NAME, creds.join(", "));
    out
}

/// Every credential name any registered widget can ask for.
fn known_secret_names() -> Vec<&'static str> {
    let mut reg = novabar_core::WidgetRegistry::new();
    if novabar_widgets::register_builtin(&mut reg).is_err() {
        return Vec::new();
    }
    reg.catalog()
        .into_iter()
        .filter_map(|d| reg.create(d.kind, &serde_json::Value::Null).ok())
        .flat_map(|w| w.config_schema())
        .filter(|f| matches!(f.kind, novabar_core::ConfigFieldKind::Secret { .. }))
        .map(|f| f.key)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parses_flags() {
        assert_eq!(parse(&[]), Mode::Run);
        assert_eq!(parse(&s(&["--version"])), Mode::Version);
        assert_eq!(parse(&s(&["-h"])), Mode::Help);
        assert_eq!(parse(&s(&["--apply-update", "C:\\x.msi"])), Mode::ApplyUpdate(PathBuf::from("C:\\x.msi")));
        assert!(matches!(parse(&s(&["--apply-update"])), Mode::BadArgs(_)));
        assert!(matches!(parse(&s(&["--bogus"])), Mode::BadArgs(_)));
    }

    #[test]
    fn known_credentials_are_listed_without_values() {
        let names = known_secret_names();
        for n in ["github_token", "anthropic_admin_key", "openai_admin_key", "deepseek_api_key"] {
            assert!(names.contains(&n), "{n}");
        }
    }
}
