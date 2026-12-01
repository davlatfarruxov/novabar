//! Monitors, DPI and fullscreen-application detection.

use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowRect, IsWindowVisible,
    MONITORINFOF_PRIMARY,
};

use super::hwnd;
use crate::{MonitorInfo, PhysRect};

fn rect(r: RECT) -> PhysRect {
    PhysRect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

fn info_for(mon: HMONITOR) -> Option<MonitorInfo> {
    let mut ex = MONITORINFOEXW::default();
    ex.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: MONITORINFOEXW starts with MONITORINFO; cbSize tells the API which one it got.
    if !unsafe { GetMonitorInfoW(mon, &mut ex as *mut MONITORINFOEXW as *mut MONITORINFO) }.as_bool() {
        return None;
    }
    let mi = ex.monitorInfo;
    let len = ex.szDevice.iter().position(|c| *c == 0).unwrap_or(ex.szDevice.len());
    let device = String::from_utf16_lossy(&ex.szDevice[..len]);
    let (mut dx, mut dy) = (96u32, 96u32);
    // SAFETY: valid monitor handle and out pointers.
    let scale = match unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) } {
        Ok(()) => dx as f32 / 96.0,
        Err(_) => 1.0,
    };
    Some(MonitorInfo {
        id: crate::stable_id(&device),
        bounds: rect(mi.rcMonitor),
        work_area: rect(mi.rcWork),
        primary: mi.dwFlags & MONITORINFOF_PRIMARY != 0,
        scale,
    })
}

unsafe extern "system" fn enum_proc(mon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `&mut Vec<MonitorInfo>` passed by `monitors()`.
    let list = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };
    if let Some(info) = info_for(mon) {
        list.push(info);
    }
    BOOL(1)
}

/// All monitors, primary first, then left-to-right / top-to-bottom.
pub fn monitors() -> Vec<MonitorInfo> {
    let mut list: Vec<MonitorInfo> = Vec::new();
    // SAFETY: the callback only runs during this call while `list` is alive.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_proc), LPARAM(&mut list as *mut _ as isize));
    }
    list.sort_by_key(|m| (!m.primary, m.bounds.left, m.bounds.top));
    list
}

/// The monitor a window is (mostly) on.
pub fn monitor_of_window(raw_hwnd: isize) -> Option<MonitorInfo> {
    // SAFETY: MonitorFromWindow tolerates any HWND value.
    let mon = unsafe { MonitorFromWindow(hwnd(raw_hwnd), MONITOR_DEFAULTTONEAREST) };
    info_for(mon)
}

fn class_name(h: windows::Win32::Foundation::HWND) -> String {
    let mut buf = [0u16; 64];
    // SAFETY: buffer is valid for its length.
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Is a fullscreen application (game, video, slideshow) in the foreground on
/// the monitor that hosts `dock_hwnd`?
///
/// Combines the shell's own notification state (D3D exclusive fullscreen,
/// presentation mode) with a geometry check for borderless-fullscreen windows.
/// The desktop and the shell's own windows never count.
pub fn foreground_is_fullscreen(dock_hwnd: isize) -> bool {
    // SAFETY: read-only queries.
    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE {
                return true;
            }
            // Borderless-fullscreen apps usually report which is
            // also used for other states, so confirm with the geometry check.
        }
        let fg = GetForegroundWindow();
        if fg.is_invalid() || fg == hwnd(dock_hwnd) || fg == GetShellWindow() || !IsWindowVisible(fg).as_bool() {
            return false;
        }
        let cls = class_name(fg);
        if matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        let (Some(fg_mon), Some(dock_mon)) = (
            info_for(MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)),
            monitor_of_window(dock_hwnd),
        ) else {
            return false;
        };
        fg_mon.bounds == dock_mon.bounds && rect(r).covers(&fg_mon.bounds)
    }
}
