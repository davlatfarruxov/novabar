//! Sandboxed WebAssembly widget plugins. See `docs/PLUGINS.md`.
//!
//! A plugin is a folder in `<data dir>/plugins/` holding `plugin.json`
//! (validated manifest) and `widget.wasm` (a module with no imports). Each
//! becomes a widget kind `plugin.<id>` in the gallery.

pub mod manifest;
pub mod runtime;
pub mod widget;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use novabar_core::{ConfigField, ConfigFieldKind, WidgetDescriptor, WidgetRegistry};

pub use manifest::Manifest;
pub use widget::{LoadedPlugin, PluginWidget};

/// At most this many plugins are loaded.
pub const MAX_PLUGINS: usize = 32;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn access_note(m: &Manifest) -> String {
    let mut parts = Vec::new();
    if m.permissions.system {
        parts.push("reads system metrics".to_owned());
    }
    if !m.permissions.http.is_empty() {
        parts.push(format!("fetches from {}", m.permissions.http.join(", ")));
    }
    if parts.is_empty() {
        "no network or system access".into()
    } else {
        parts.join("; ")
    }
}

/// Load one plugin folder.
pub fn load_plugin(dir: &Path) -> Result<LoadedPlugin, String> {
    let manifest_path = dir.join(manifest::MANIFEST_FILE);
    let meta = std::fs::metadata(&manifest_path).map_err(|e| format!("{}: {e}", manifest::MANIFEST_FILE))?;
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err("plugin.json is too large".into());
    }
    let json = std::fs::read_to_string(&manifest_path).map_err(|e| e.to_string())?;
    let manifest = Manifest::parse(&json).map_err(|e| e.to_string())?;
    let wasm_path = dir.join(manifest::MODULE_FILE);
    let size = std::fs::metadata(&wasm_path).map_err(|e| format!("{}: {e}", manifest::MODULE_FILE))?.len();
    if size > runtime::MAX_MODULE_BYTES as u64 {
        return Err(runtime::SandboxError::TooLarge.to_string());
    }
    let bytes = std::fs::read(&wasm_path).map_err(|e| e.to_string())?;
    let module = runtime::PluginModule::compile(&bytes).map_err(|e| e.to_string())?;
    let descriptor: &'static WidgetDescriptor = Box::leak(Box::new(WidgetDescriptor {
        kind: leak(manifest.kind()),
        name: leak(manifest.name.clone()),
        category: manifest.category.into(),
        description: leak(format!(
            "{} Plugin by {} (v{}): {}.",
            manifest.description,
            manifest.author,
            manifest.version,
            access_note(&manifest)
        )),
        default_size: manifest.default_size.into(),
        icon: leak(manifest.icon.clone()),
    }));
    let schema = manifest
        .config
        .iter()
        .map(|f| ConfigField {
            key: leak(f.key.clone()),
            label: leak(f.label.clone()),
            kind: match &f.kind {
                manifest::FieldKind::Bool { .. } => ConfigFieldKind::Bool,
                manifest::FieldKind::Choice { options, .. } => ConfigFieldKind::Choice(Box::leak(
                    options.iter().map(|(v, l)| (leak(v.clone()), leak(l.clone()))).collect::<Vec<_>>().into_boxed_slice(),
                )),
                manifest::FieldKind::Number { min, max, step, .. } => ConfigFieldKind::Number { min: *min, max: *max, step: *step },
                manifest::FieldKind::Text { placeholder, max_len, .. } => {
                    ConfigFieldKind::Text { placeholder: leak(placeholder.clone()), max_len: *max_len }
                }
            },
        })
        .collect();
    Ok(LoadedPlugin { manifest, module, descriptor, schema })
}

/// Load every plugin folder in `dir` into `registry`. Returns what loaded and
/// what failed (folder, reason); a broken plugin never stops the others.
pub fn load_dir(registry: &mut WidgetRegistry, dir: &Path) -> (Vec<String>, Vec<(PathBuf, String)>) {
    let mut loaded = Vec::new();
    let mut failed = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return (loaded, failed) };
    let mut dirs: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    for path in dirs {
        if loaded.len() >= MAX_PLUGINS {
            failed.push((path, format!("more than {MAX_PLUGINS} plugins")));
            continue;
        }
        match load_plugin(&path) {
            Ok(p) => {
                let plugin = Arc::new(p);
                let descriptor = plugin.descriptor;
                let create = {
                    let plugin = plugin.clone();
                    Arc::new(move || Box::new(PluginWidget::new(plugin.clone())) as Box<dyn novabar_core::Widget>)
                };
                match registry.register_dynamic(descriptor, create) {
                    Ok(()) => loaded.push(descriptor.kind.to_owned()),
                    Err(e) => failed.push((path, e.to_string())),
                }
            }
            Err(e) => failed.push((path, e)),
        }
    }
    (loaded, failed)
}
