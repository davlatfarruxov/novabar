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
    /// Stable identity: FNV-1a hash of the OS device name (e.g. `\\.\DISPLAY2`).
    /// Unlike the enumeration index it survives monitors being reordered.
    pub id: u64,
    pub bounds: PhysRect,
    /// Bounds minus the taskbar and app bars.
    pub work_area: PhysRect,
    pub primary: bool,
    /// Effective scale factor (1.0 = 96 DPI).
    pub scale: f32,
}

/// A global keyboard shortcut such as `Ctrl+Alt+N`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Windows virtual-key code (A–Z, 0–9, F1–F24, Space).
    pub vk: u32,
}

impl KeyCombo {
    /// Parse `Ctrl+Alt+N`-style text (case-insensitive, any order of
    /// modifiers). At least one of Ctrl/Alt/Win is required so a shortcut can
    /// never swallow plain typing.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut c = KeyCombo { ctrl: false, alt: false, shift: false, win: false, vk: 0 };
        let parts: Vec<&str> = text.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
        let Some((key, mods)) = parts.split_last() else { return Err("empty shortcut".into()) };
        for m in mods {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => c.ctrl = true,
                "alt" => c.alt = true,
                "shift" => c.shift = true,
                "win" | "windows" | "super" | "meta" => c.win = true,
                other => return Err(format!("unknown modifier “{other}”")),
            }
        }
        if !(c.ctrl || c.alt || c.win) {
            return Err("use at least one of Ctrl, Alt or Win".into());
        }
        let k = key.to_ascii_uppercase();
        c.vk = match k.as_str() {
            "SPACE" => 0x20,
            s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => s.as_bytes()[0] as u32,
            s if s.starts_with('F') && s.len() <= 3 => match s[1..].parse::<u32>() {
                Ok(n @ 1..=24) => 0x6F + n,
                _ => return Err(format!("unknown key “{key}”")),
            },
            _ => return Err(format!("unknown key “{key}”")),
        };
        Ok(c)
    }

    /// Canonical text, e.g. `Ctrl+Alt+N`.
    pub fn label(&self) -> String {
        let mut s = String::new();
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+"), (self.win, "Win+")] {
            if on {
                s.push_str(name);
            }
        }
        match self.vk {
            0x20 => s.push_str("Space"),
            0x70..=0x87 => s.push_str(&format!("F{}", self.vk - 0x6F)),
            vk => s.push(char::from_u32(vk).unwrap_or('?')),
        }
        s
    }
}

/// FNV-1a 64-bit hash, used for stable monitor ids.
pub fn stable_id(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys() {
        let c = KeyCombo::parse("ctrl + alt + n").unwrap();
        assert_eq!((c.ctrl, c.alt, c.shift, c.win, c.vk), (true, true, false, false, b'N' as u32));
        assert_eq!(c.label(), "Ctrl+Alt+N");
        assert_eq!(KeyCombo::parse("Win+Shift+F12").unwrap().label(), "Shift+Win+F12");
        assert_eq!(KeyCombo::parse("Alt+Space").unwrap().vk, 0x20);
        assert!(KeyCombo::parse("N").is_err(), "needs a modifier");
        assert!(KeyCombo::parse("Shift+N").is_err(), "Shift alone would capture typing");
        assert!(KeyCombo::parse("Ctrl+F25").is_err());
        assert!(KeyCombo::parse("Ctrl+Hyper+N").is_err());
        assert!(KeyCombo::parse("Ctrl+").is_err());
        assert!(KeyCombo::parse("Ctrl+NN").is_err());
    }

    #[test]
    fn rect_math() {
        let mon = PhysRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let win = PhysRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let small = PhysRect { left: 10, top: 10, right: 800, bottom: 600 };
        assert!(win.covers(&mon));
        assert!(!small.covers(&mon));
        assert_eq!(mon.width(), 1920);
        assert_eq!(mon.height(), 1080);
        assert_eq!(stable_id(r"\\.\DISPLAY1"), stable_id(r"\\.\DISPLAY1"));
        assert_ne!(stable_id(r"\\.\DISPLAY1"), stable_id(r"\\.\DISPLAY2"));
    }
}
