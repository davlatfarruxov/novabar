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
    /// Name of a user theme from the themes folder; overrides `theme`.
    pub custom_theme: Option<String>,
    /// Global shortcuts, e.g. "Ctrl+Alt+N" (validated by the platform layer).
    pub hotkey_expand: String,
    pub hotkey_visible: String,
    /// Distance from the screen edge in logical pixels.
    pub edge_offset: f32,
    /// Interface language: "system", "en", "uz" or "ru".
    pub language: String,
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
            custom_theme: None,
            hotkey_expand: "Ctrl+Alt+N".into(),
            hotkey_visible: "Ctrl+Alt+H".into(),
            language: "system".into(),
        }
    }
}

impl AppSettings {
    pub const STORAGE_KEY: &'static str = "app_settings";

    /// The language to use: the explicit choice, or the OS language.
    pub fn ui_language(&self) -> crate::i18n::Lang {
        crate::i18n::Lang::from_code(&self.language).unwrap_or_else(crate::i18n::Lang::system)
    }

    /// Clamp values that come from disk into sane ranges.
    pub fn sanitized(mut self) -> Self {
        if !self.edge_offset.is_finite() {
            self.edge_offset = 8.0;
        }
        self.edge_offset = self.edge_offset.clamp(0.0, 64.0);
        for h in [&mut self.hotkey_expand, &mut self.hotkey_visible] {
            if h.len() > 40 {
                h.truncate(40);
            }
        }
        if !matches!(self.language.as_str(), "system" | "en" | "uz" | "ru") {
            self.language = "system".into();
        }
        if let Some(t) = &self.custom_theme {
            if t.is_empty() || t.chars().count() > 40 {
                self.custom_theme = None;
            }
        }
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
