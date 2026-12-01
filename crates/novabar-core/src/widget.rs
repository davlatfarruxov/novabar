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
    /// Card body. `Metric` uses the fields above; the others carry their own data.
    pub body: WidgetBody,
}

/// The layout primitive an expanded card uses. Widgets (including future
/// plugins) compose from this fixed vocabulary, so the UI can draw any widget
/// without knowing about it.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum WidgetBody {
    /// Value, detail, sparkline and progress bar.
    #[default]
    Metric,
    Calendar(CalendarView),
    /// Checkable, removable items with an "add" input.
    List(ListView),
    /// Free-form editable text.
    Text(TextView),
    /// Headline/subline with a row of buttons (media transport, volume...).
    Controls(ControlsView),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ControlsView {
    pub headline: String,
    pub subline: String,
    /// Small text under the buttons, e.g. the source app.
    pub caption: String,
    pub buttons: Vec<ControlButton>,
    /// Optional 0..=1 level bar (e.g. volume).
    pub level: Option<f32>,
}

/// A button; clicking sends `WidgetAction::Named(id)`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ControlButton {
    pub id: String,
    /// SVG path data, 24x24 viewbox.
    pub icon: String,
    /// Accessible label / tooltip.
    pub label: String,
    pub enabled: bool,
    /// Emphasised (larger, filled) button such as play/pause.
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CalendarView {
    /// e.g. "December 2026"
    pub title: String,
    /// Seven short weekday labels in display order.
    pub weekdays: Vec<String>,
    /// Always 42 cells (6 weeks) so the card height never jumps.
    pub days: Vec<CalendarDay>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CalendarDay {
    pub label: String,
    pub in_month: bool,
    pub today: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListView {
    pub items: Vec<ListItem>,
    pub placeholder: String,
    /// When false the UI hides the add-item input (e.g. list is full).
    pub can_add: bool,
    /// Display-only rows (no checkboxes, toggling or removing), e.g. calendar events.
    pub readonly: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListItem {
    /// Stable id within this widget instance (fits in an i32 for the UI).
    pub id: i32,
    pub text: String,
    pub done: bool,
    /// Short leading label, e.g. an event's time (read-only lists).
    pub secondary: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextView {
    pub text: String,
    pub placeholder: String,
    pub max_chars: usize,
}

/// User interaction routed from the UI to a widget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WidgetAction {
    /// Primary click on the widget's expanded card.
    Activate,
    /// Named secondary action declared by the widget.
    Named(String),
    /// Previous/next page (e.g. calendar month).
    Navigate(i32),
    AddItem(String),
    ToggleItem(i32),
    RemoveItem(i32),
    SetText(String),
}

/// A user-facing alert raised by a widget (e.g. a timer finished). Shown as
/// a Windows notification by the shell; widgets never show UI themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
}

/// Ask the application to connect or disconnect an OAuth account (the
/// widget names the account; the app runs the browser sign-in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountAction {
    Connect(&'static str),
    Disconnect(&'static str),
}

/// What an action changed, so the host knows what to persist or execute.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ActionOutcome {
    /// The view may have changed.
    pub view: bool,
    /// Configuration changed (persist `config()`).
    pub config: bool,
    /// User data changed (persist `state()`).
    pub state: bool,
    /// A system change to execute (widgets never do I/O themselves).
    pub command: Option<crate::metrics::SystemCommand>,
    /// An account sign-in/sign-out for the app to perform.
    pub account: Option<AccountAction>,
}

impl ActionOutcome {
    pub const NONE: Self = Self { view: false, config: false, state: false, command: None, account: None };
    pub const VIEW: Self = Self { view: true, ..Self::NONE };
    pub const CONFIG: Self = Self { view: true, config: true, ..Self::NONE };
    pub const STATE: Self = Self { view: true, state: true, ..Self::NONE };

    pub const fn command(c: crate::metrics::SystemCommand) -> Self {
        Self { command: Some(c), ..Self::NONE }
    }

    pub const fn account(a: AccountAction) -> Self {
        Self { account: Some(a), ..Self::NONE }
    }
}

/// One user-editable configuration option, rendered generically by the gallery.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigField {
    /// Key in the widget's JSON config object.
    pub key: &'static str,
    pub label: &'static str,
    pub kind: ConfigFieldKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigFieldKind {
    Bool,
    /// Stored as the selected option's `value` string.
    Choice(&'static [(&'static str, &'static str)]),
    Number { min: f64, max: f64, step: f64 },
    /// Free text (validated by the widget's `configure`).
    Text { placeholder: &'static str, max_len: usize },
    /// A credential stored in the OS vault under the field's `key` (shared by
    /// every widget that names the same key). Never part of the config JSON.
    Secret { hint: &'static str },
    /// An OAuth account stored in the OS vault under the field's `key`;
    /// the gallery shows its status with Connect / Disconnect.
    Account { hint: &'static str },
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

    /// Options the user may edit; keys must exist in [`Widget::config`].
    fn config_schema(&self) -> Vec<ConfigField> {
        Vec::new()
    }

    /// User data owned by this instance (notes text, to-do items...).
    /// Persisted separately from configuration. `None` = stateless widget.
    fn state(&self) -> Option<serde_json::Value> {
        None
    }

    /// Restore user data saved by [`Widget::state`]. Input is untrusted; a
    /// widget must validate it and may ignore what it cannot use.
    fn restore_state(&mut self, _state: &serde_json::Value) -> Result<(), ConfigError> {
        Ok(())
    }

    /// Handle a user interaction.
    fn on_action(&mut self, _action: &WidgetAction) -> ActionOutcome {
        ActionOutcome::NONE
    }

    /// External data this instance needs, given its current config.
    fn data_request(&self) -> Option<crate::integration::DataRequest> {
        None
    }

    /// Receive the result of the last [`Widget::data_request`].
    fn on_data(&mut self, _result: &crate::integration::DataResult) {}

    /// Hand over a pending alert, if any (polled after updates and actions).
    fn take_notification(&mut self) -> Option<Notification> {
        None
    }

    /// True (once) when `state()` changed outside an action, e.g. a timer
    /// finished or a daily reset happened, so the host persists it.
    fn take_state_changed(&mut self) -> bool {
        false
    }
}
