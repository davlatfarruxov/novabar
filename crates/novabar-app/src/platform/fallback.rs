//! Portable fallback for development on non-Windows hosts.
//!
//! There is no tray, global hotkey, fullscreen detection, backdrop or
//! autostart here; those are Windows features and are reported as such.
// Visibility/edge/theme/autostart are driven by the Windows tray & hotkeys;
// the non-Windows dev preview has no shell, so those paths are unused there.
#![cfg_attr(not(windows), allow(dead_code))]

use novabar_core::Backdrop;
use novabar_ui::slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use novabar_ui::DockWindow;
use novabar_windows::{MonitorInfo, PhysRect};

pub struct NativeWindow;

impl NativeWindow {
    pub fn attach(_ui: &DockWindow) -> Option<Self> {
        Some(Self)
    }

    pub fn set_rect(&self, ui: &DockWindow, rect: PhysRect) {
        ui.window().set_position(PhysicalPosition::new(rect.left, rect.top));
        ui.window().set_size(PhysicalSize::new(rect.width().max(1) as u32, rect.height().max(1) as u32));
    }

    pub fn set_visible(&self, ui: &DockWindow, visible: bool) {
        let _ = if visible { ui.window().show() } else { ui.window().hide() };
    }

    /// X11/Wayland windows take focus on click already.
    pub fn set_keyboard_focusable(&self, _focusable: bool) {}

    pub fn apply_backdrop(&self, backdrop: Backdrop, _dark: bool) -> bool {
        backdrop == Backdrop::Glass
    }
}

/// Without OS monitor enumeration, assume one 1920x1080 display at the
/// window's current scale factor. Override with `NOVABAR_SCREEN=WxH`.
pub fn monitors() -> Vec<MonitorInfo> {
    let (w, h) = std::env::var("NOVABAR_SCREEN")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1920, 1080));
    let r = PhysRect { left: 0, top: 0, right: w, bottom: h };
    vec![MonitorInfo { id: novabar_windows::stable_id("primary"), bounds: r, work_area: r, primary: true, scale: 1.0 }]
}

pub fn system_prefers_dark() -> bool {
    true
}

pub fn autostart_enabled() -> bool {
    false
}

pub fn set_autostart(_enabled: bool) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "autostart is Windows-only"))
}

/// Best effort: ask the desktop to open the folder.
pub fn open_folder(path: &std::path::Path) -> std::io::Result<()> {
    std::process::Command::new("xdg-open").arg(path).spawn().map(|_| ())
}

/// Open an `https://` URL in the desktop's browser.
pub fn open_url(url: &str) -> std::io::Result<()> {
    if !url.starts_with("https://") {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "only https URLs are opened"));
    }
    std::process::Command::new("xdg-open").arg(url).spawn().map(|_| ())
}

pub const IS_WINDOWS: bool = false;

// ---- secrets (development fallback) -------------------------------------
//
// NovaBar's credential store is Windows Credential Manager. On other hosts
// the dev preview keeps secrets in memory only (lost on exit) and can read
// `NOVABAR_SECRET_<NAME>` from the environment. Nothing is written to disk.

static SECRETS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
    std::sync::LazyLock::new(Default::default);

pub fn secret_get(name: &str) -> Option<String> {
    if let Some(v) = SECRETS.lock().ok().and_then(|m| m.get(name).cloned()) {
        return Some(v);
    }
    std::env::var(format!("NOVABAR_SECRET_{}", name.to_ascii_uppercase())).ok().filter(|v| !v.is_empty())
}

pub fn secret_set(name: &str, value: &str) -> std::io::Result<()> {
    SECRETS.lock().map_err(|_| std::io::Error::other("lock poisoned"))?.insert(name.to_owned(), value.to_owned());
    Ok(())
}

pub fn secret_delete(name: &str) -> std::io::Result<()> {
    SECRETS.lock().map_err(|_| std::io::Error::other("lock poisoned"))?.remove(name);
    Ok(())
}

pub const SECRET_STORE_NAME: &str = "memory (dev preview)";
