//! Win32 implementations. All `unsafe` blocks call documented Win32 APIs with
//! valid, properly sized arguments; HWNDs are passed around as `isize` so the
//! handles can cross thread boundaries (Win32 window handles are global).

mod autostart;
mod credentials;
mod display;
mod dock_window;
mod instance;
mod shell;
mod system_theme;

pub use autostart::{attach_parent_console, autostart_enabled, installed_dir, open_folder, open_url, set_autostart};
pub use credentials::{secret_delete, secret_get, secret_set};
pub use display::{foreground_is_fullscreen, monitor_of_window, monitors};
pub use dock_window::{
    apply_backdrop, apply_dock_style, reassert_topmost, set_keyboard_focusable, set_visible,
    set_window_rect, BackdropKind,
};
pub use instance::SingleInstance;
pub use shell::{Hotkey, HotkeyBindings, ShellEvent, ShellHandle, TrayCommand, TrayMenuState};
pub use system_theme::system_prefers_dark;

use windows::Win32::Foundation::HWND;

pub(crate) fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

/// Encode a Rust string as a NUL-terminated UTF-16 buffer.
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
