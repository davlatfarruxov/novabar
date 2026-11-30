//! Native Windows integration.
//!
//! Every API here is a thin, documented wrapper over Win32/DWM. On non-Windows
//! targets the crate is empty; the application provides fallbacks.

/// A rectangle in physical (device) pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PhysRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PhysRect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    /// True when `self` covers `other` entirely.
    pub fn covers(&self, other: &PhysRect) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }
}

/// One display as reported by the OS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorInfo {
    pub bounds: PhysRect,
    /// Bounds minus the taskbar and app bars.
    pub work_area: PhysRect,
    pub primary: bool,
    /// Effective scale factor (1.0 = 96 DPI).
    pub scale: f32,
}

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_math() {
        let mon = PhysRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let win = PhysRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let small = PhysRect { left: 10, top: 10, right: 800, bottom: 600 };
        assert!(win.covers(&mon));
        assert!(!small.covers(&mon));
        assert_eq!(mon.width(), 1920);
        assert_eq!(mon.height(), 1080);
    }
}
