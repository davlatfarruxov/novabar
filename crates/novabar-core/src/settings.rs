//! User settings persisted in SQLite as a versioned JSON document.
//!
//! Every field has a serde default, so settings written by older versions load
//! cleanly and unknown/invalid values fall back instead of failing startup.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockEdge {
    #[default]
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Dark,
    Light,
}

/// How the dock's translucent background is produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    /// NovaBar draws its own glass (any corner radius, soft shadow). Works everywhere.
    #[default]
    Glass,
    /// Windows 11 DWM acrylic blur behind the window (22H2+).
    Acrylic,
    /// Windows 11 DWM Mica (22H2+).
    Mica,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub edge: DockEdge,
    /// Index into the OS monitor list; `None` = primary monitor.
    pub monitor: Option<usize>,
    /// Preferred display by stable id (wins over `monitor` when connected).
    pub monitor_id: Option<u64>,
    pub theme: ThemeMode,
    pub backdrop: Backdrop,
    pub expand_on_hover: bool,
    /// Hide the dock while a fullscreen app (game, video, presentation) is focused.
    pub hide_on_fullscreen: bool,
    /// Check the publisher's signed update feed (only if the build has one).
    pub check_updates: bool,
    /// Distance from the screen edge in logical pixels.
    pub edge_offset: f32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            edge: DockEdge::Top,
            monitor: None,
            monitor_id: None,
            theme: ThemeMode::System,
            backdrop: Backdrop::Glass,
            expand_on_hover: true,
            hide_on_fullscreen: true,
            edge_offset: 8.0,
            check_updates: true,
        }
    }
}

impl AppSettings {
    pub const STORAGE_KEY: &'static str = "app_settings";

    /// Clamp values that come from disk into sane ranges.
    pub fn sanitized(mut self) -> Self {
        if !self.edge_offset.is_finite() {
            self.edge_offset = 8.0;
        }
        self.edge_offset = self.edge_offset.clamp(0.0, 64.0);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_uses_defaults() {
        let s: AppSettings = serde_json::from_str(r#"{"edge":"bottom"}"#).unwrap();
        assert_eq!(s.edge, DockEdge::Bottom);
        assert_eq!(s.theme, ThemeMode::System);
        assert!(s.expand_on_hover);
    }

    #[test]
    fn sanitizes_out_of_range() {
        let s = AppSettings { edge_offset: 1e9, ..Default::default() }.sanitized();
        assert_eq!(s.edge_offset, 64.0);
        let s = AppSettings { edge_offset: f32::NAN, ..Default::default() }.sanitized();
        assert_eq!(s.edge_offset, 8.0);
    }

    #[test]
    fn roundtrip() {
        let s = AppSettings { backdrop: Backdrop::Acrylic, monitor: Some(1), ..Default::default() };
        let back: AppSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s, back);
    }
}
