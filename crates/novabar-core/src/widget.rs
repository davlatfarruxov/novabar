//! The widget contract.
//!
//! The conceptual `render()` from the product brief is adapted to a retained-mode
//! UI toolkit: a widget never draws. It exposes [`Widget::view`], a cheap,
//! comparable description of its current state, and the host only pushes a view
//! to the UI when it differs from the previous one. That is what keeps idle
//! rendering at zero.

use std::time::Duration;

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::metrics::SystemSnapshot;

/// Category used for grouping in the dock and the (future) widget gallery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetCategory {
    Productivity,
    System,
    Ai,
    Developer,
    Media,
    Internet,
}

impl WidgetCategory {
    pub const ALL: [WidgetCategory; 6] = [
        Self::Productivity,
        Self::System,
        Self::Ai,
        Self::Developer,
        Self::Media,
        Self::Internet,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Productivity => "Productivity",
            Self::System => "System",
            Self::Ai => "AI",
            Self::Developer => "Developer",
            Self::Media => "Media",
            Self::Internet => "Internet",
        }
    }
}

/// Footprint of a widget's expanded card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl WidgetSize {
    /// Width in logical pixels of the expanded card for this size.
    pub fn card_width(self) -> f32 {
        match self {
            Self::Small => 132.0,
            Self::Medium => 172.0,
            Self::Large => 236.0,
        }
    }
}

/// Static metadata describing a widget kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetDescriptor {
    /// Stable identifier, e.g. `"system.cpu"`. Persisted in the database.
    pub kind: &'static str,
    pub name: &'static str,
    pub category: WidgetCategory,
    pub description: &'static str,
    pub default_size: WidgetSize,
    /// SVG path data in a 24x24 viewbox, drawn as the widget's icon.
    pub icon: &'static str,
}

/// When a widget wants [`Widget::update`] to be called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateTrigger {
    /// Called on a fixed cadence, independent of system sampling.
    Interval(Duration),
    /// Called each time the monitoring service publishes a new snapshot.
    SystemSample,
}

/// Visual health of a widget's value, mapped to theme colors by the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    #[default]
    Normal,
    Warning,
    Critical,
    /// The metric exists in principle but this machine/driver does not expose it.
    Unsupported,
    /// Waiting for the first sample.
    Pending,
}

/// Everything the UI needs to draw a widget, in compact and expanded form.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WidgetView {
    /// Short text for the compact pill, e.g. `"14:05"` or `"23%"`.
    pub compact: String,
    /// Card heading, e.g. `"CPU"`.
    pub title: String,
    /// Large value on the expanded card.
    pub value: String,
    /// Secondary line on the expanded card.
    pub detail: String,
    /// Optional 0..=1 fill for a progress bar.
    pub progress: Option<f32>,
    pub health: Health,
    /// Recent values in 0..=1 for a sparkline (oldest first). Empty = no sparkline.
    pub history: Vec<f32>,
}

/// User interaction routed from the UI to a widget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WidgetAction {
    /// Primary click on the widget's expanded card.
    Activate,
    /// Named secondary action declared by the widget.
    Named(String),
}

/// Data available to a widget during [`Widget::update`].
#[derive(Debug, Clone, Copy)]
pub struct UpdateContext<'a> {
    pub now: DateTime<Local>,
    pub system: &'a SystemSnapshot,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ConfigError {
    #[error("invalid widget configuration: {0}")]
    Invalid(String),
}

impl From<serde_json::Error> for ConfigError {
    fn from(e: serde_json::Error) -> Self {
        ConfigError::Invalid(e.to_string())
    }
}

/// The trait every NovaBar widget implements.
///
/// Widgets must be `Send`: they live on the background host task, never on the
/// UI thread, so a slow widget can never stall animations.
pub trait Widget: Send {
    fn descriptor(&self) -> &'static WidgetDescriptor;

    /// Stable kind identifier (see [`WidgetDescriptor::kind`]).
    fn id(&self) -> &str {
        self.descriptor().kind
    }

    fn name(&self) -> &str {
        self.descriptor().name
    }

    fn category(&self) -> WidgetCategory {
        self.descriptor().category
    }

    fn update_trigger(&self) -> UpdateTrigger;

    /// Refresh internal state. Must be cheap and non-blocking; slow I/O belongs
    /// in an integration task that feeds the widget.
    fn update(&mut self, ctx: &UpdateContext<'_>);

    /// Describe the current state for the UI (the retained-mode `render`).
    fn view(&self) -> WidgetView;

    /// Apply a configuration (validated; the source is untrusted JSON from disk).
    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError>;

    /// Current configuration, for persistence.
    fn config(&self) -> serde_json::Value;

    /// Handle a user interaction. Return `true` if the view may have changed.
    fn on_action(&mut self, _action: &WidgetAction) -> bool {
        false
    }
}
