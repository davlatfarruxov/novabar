//! Windows implementation backed by `novabar-windows`.

use novabar_core::Backdrop;
use novabar_ui::slint::ComponentHandle;
use novabar_ui::DockWindow;
use novabar_windows as nw;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub use nw::{Hotkey, HotkeyBindings, ShellEvent, ShellHandle, SingleInstance, TrayCommand, TrayMenuState};

pub struct NativeWindow {
    hwnd: isize,
}

impl NativeWindow {
    /// Resolve the HWND of the (already shown) Slint window and turn it into a
    /// dock surface: tool window, topmost, never activates.
    pub fn attach(ui: &DockWindow) -> Option<Self> {
        let handle = ui.window().window_handle();
        let raw = handle.window_handle().ok()?.as_raw();
        let RawWindowHandle::Win32(h) = raw else {
            tracing::error!("unexpected window handle type");
            return None;
        };
        let hwnd = h.hwnd.get();
        nw::apply_dock_style(hwnd, true);
        Some(Self { hwnd })
    }

    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    pub fn set_rect(&self, _ui: &DockWindow, rect: nw::PhysRect) {
        nw::set_window_rect(self.hwnd, rect);
    }

    pub fn set_visible(&self, _ui: &DockWindow, visible: bool) {
        nw::set_visible(self.hwnd, visible);
        if visible {
            nw::reassert_topmost(self.hwnd);
        }
    }

    pub fn set_keyboard_focusable(&self, focusable: bool) {
        nw::set_keyboard_focusable(self.hwnd, focusable);
    }

    /// Apply the material. Returns `false` when the OS cannot provide it
    /// (Windows 10 / Windows 11 before 22H2); the caller falls back to glass.
    pub fn apply_backdrop(&self, backdrop: Backdrop, dark: bool) -> bool {
        let kind = match backdrop {
            Backdrop::Glass => nw::BackdropKind::None,
            Backdrop::Acrylic => nw::BackdropKind::Acrylic,
            Backdrop::Mica => nw::BackdropKind::Mica,
        };
        let ok = nw::apply_backdrop(self.hwnd, kind, dark);
        if !ok && kind != nw::BackdropKind::None {
            nw::apply_backdrop(self.hwnd, nw::BackdropKind::None, dark);
            return false;
        }
        true
    }
}

pub fn monitors() -> Vec<nw::MonitorInfo> {
    nw::monitors()
}

pub fn system_prefers_dark() -> bool {
    nw::system_prefers_dark()
}

pub fn autostart_enabled() -> bool {
    nw::autostart_enabled()
}

pub fn set_autostart(enabled: bool) -> std::io::Result<()> {
    nw::set_autostart(enabled)
}

pub fn open_folder(path: &std::path::Path) -> std::io::Result<()> {
    nw::open_folder(path)
}

pub fn open_url(url: &str) -> std::io::Result<()> {
    nw::open_url(url)
}

pub const IS_WINDOWS: bool = true;

/// Credentials live in Windows Credential Manager (DPAPI-protected, per user).
pub fn secret_get(name: &str) -> Option<String> {
    nw::secret_get(name)
}

pub fn secret_set(name: &str, value: &str) -> std::io::Result<()> {
    nw::secret_set(name, value)
}

pub fn secret_delete(name: &str) -> std::io::Result<()> {
    nw::secret_delete(name)
}

pub const SECRET_STORE_NAME: &str = "Windows Credential Manager";
