//! Turning a toolkit-created window into an OS-level dock surface.

use core::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE,
    DWMSBT_TRANSIENTWINDOW, DWMWA_BORDER_COLOR, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DWMWCP_ROUND, DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
    WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

use super::hwnd;

/// DWM `DWMWA_COLOR_NONE`: suppress the 1px system border.
const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackdropKind {
    /// No system material; the app renders its own translucent glass.
    None,
    Acrylic,
    Mica,
}

fn set_attr<T>(h: HWND, attr: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE, value: &T) -> bool {
    // SAFETY: `value` points to a live T and the size passed matches it.
    unsafe {
        DwmSetWindowAttribute(h, attr, value as *const T as *const c_void, std::mem::size_of::<T>() as u32)
    }
    .map_err(|e| tracing::debug!(?attr, error = %e, "DwmSetWindowAttribute failed (older Windows?)"))
    .is_ok()
}

/// Make the window behave like a shell surface:
/// tool window (no taskbar button, no Alt+Tab), never steals focus, topmost.
///
/// The window must already exist. Changing `WS_EX_APPWINDOW/TOOLWINDOW` on a
/// visible window only takes effect after a hide/show, which we do here.
pub fn apply_dock_style(raw_hwnd: isize, no_activate: bool) {
    let h = hwnd(raw_hwnd);
    // SAFETY: plain style manipulation on a window owned by this process.
    unsafe {
        let mut ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        ex &= !WS_EX_APPWINDOW.0;
        ex |= WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0;
        if no_activate {
            ex |= WS_EX_NOACTIVATE.0;
        } else {
            ex &= !WS_EX_NOACTIVATE.0;
        }
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex as isize);
        let _ = ShowWindow(h, SW_HIDE);
        if let Err(e) = SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        ) {
            tracing::warn!(error = %e, "SetWindowPos(HWND_TOPMOST) failed");
        }
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
}

/// Configure DWM rendering of the dock.
///
/// With [`BackdropKind::None`] we disable DWM rounding and border because the
/// app draws its own rounded glass with a soft shadow on a transparent
/// surface. With Acrylic/Mica, DWM provides the blur and rounds the corners.
pub fn apply_backdrop(raw_hwnd: isize, kind: BackdropKind, dark: bool) -> bool {
    let h = hwnd(raw_hwnd);
    let dark_flag: i32 = dark as i32;
    set_attr(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark_flag);
    set_attr(h, DWMWA_BORDER_COLOR, &COLORREF(DWMWA_COLOR_NONE));
    let (corner, backdrop, margin) = match kind {
        BackdropKind::None => (DWMWCP_DONOTROUND, DWMSBT_NONE, 0),
        BackdropKind::Acrylic => (DWMWCP_ROUND, DWMSBT_TRANSIENTWINDOW, -1),
        BackdropKind::Mica => (DWMWCP_ROUND, DWMSBT_MAINWINDOW, -1),
    };
    set_attr::<DWM_WINDOW_CORNER_PREFERENCE>(h, DWMWA_WINDOW_CORNER_PREFERENCE, &corner);
    // A -1 margin ("sheet of glass") lets the system backdrop show through
    // transparent client pixels; 0 restores normal composition.
    let m = MARGINS { cxLeftWidth: margin, cxRightWidth: margin, cyTopHeight: margin, cyBottomHeight: margin };
    // SAFETY: valid HWND and MARGINS pointer.
    if let Err(e) = unsafe { DwmExtendFrameIntoClientArea(h, &m) } {
        tracing::debug!(error = %e, "DwmExtendFrameIntoClientArea failed");
    }
    // Returns false on Windows 10 / Windows 11 < 22H2 where system backdrops do not exist.
    set_attr::<DWM_SYSTEMBACKDROP_TYPE>(h, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop)
}

/// Show or hide without activating (the dock must never steal focus).
pub fn set_visible(raw_hwnd: isize, visible: bool) {
    // SAFETY: ShowWindow on our own window.
    unsafe {
        let _ = ShowWindow(hwnd(raw_hwnd), if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}

/// Move and resize in one `SetWindowPos` call (physical pixels), so the glass
/// never visibly jumps between a separate move and resize.
pub fn set_window_rect(raw_hwnd: isize, rect: crate::PhysRect) {
    // SAFETY: SetWindowPos on our own window.
    if let Err(e) = unsafe {
        SetWindowPos(
            hwnd(raw_hwnd),
            None,
            rect.left,
            rect.top,
            rect.width().max(1),
            rect.height().max(1),
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    } {
        tracing::warn!(error = %e, "SetWindowPos failed");
    }
}

/// Re-assert topmost (other topmost windows can be raised above us).
pub fn reassert_topmost(raw_hwnd: isize) {
    // SAFETY: z-order change on our own window.
    unsafe {
        let _ = SetWindowPos(
            hwnd(raw_hwnd),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Allow or forbid keyboard focus. The dock is normally `WS_EX_NOACTIVATE` so
/// clicks never steal focus from the user's app; while a text field in the
/// dock is being edited it must become the foreground window to receive keys.
pub fn set_keyboard_focusable(raw_hwnd: isize, focusable: bool) {
    let h = hwnd(raw_hwnd);
    // SAFETY: style change + activation request on our own window. The user
    // just clicked into the dock, so the foreground-lock rules permit it.
    unsafe {
        let mut ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if focusable {
            ex &= !WS_EX_NOACTIVATE.0;
        } else {
            ex |= WS_EX_NOACTIVATE.0;
        }
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex as isize);
        if focusable {
            let _ = SetForegroundWindow(h);
        }
    }
}
