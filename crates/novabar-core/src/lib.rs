//! NovaBar core: the contracts every other crate builds on.
//!
//! Nothing in this crate knows about Slint, Win32 or SQLite. Widgets produce a
//! [`WidgetView`] (a plain data description of what to show) and the UI layer
//! decides how to draw it. That keeps widgets independent, testable and
//! loadable without touching the dock.

pub mod format;
pub mod host;
pub mod i18n;
pub mod missing;
pub mod integration;
pub mod metrics;
pub mod registry;
pub mod settings;
pub mod theme;
pub mod widget;

pub use host::{HostUpdate, WidgetHost, WidgetInstanceSpec};
pub use integration::{DataError, DataRequest, DataResult};
pub use metrics::{
    BatteryInfo, BrightnessInfo, BrightnessSource, DiskInfo, History, IoRate, MediaInfo, MemoryInfo, Metric, NetworkRate,
    PlaybackState, SystemCommand, SystemSnapshot, VolumeInfo, WifiInfo,
};
pub use registry::{WidgetFactory, WidgetRegistry};
pub use settings::{AppSettings, Backdrop, DockEdge, ThemeMode};
pub use theme::{Rgba, Theme};
pub use widget::{
    AccountAction, ActionOutcome, CalendarDay, CalendarView, ControlButton, ControlsView, ConfigError, ConfigField, ConfigFieldKind, Health,
    ListItem, ListView, Notification, TextView, UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody,
    WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
