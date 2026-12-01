//! Clock widget: local time, date and progress through the day.

use std::time::Duration;

use chrono::{DateTime, Local, Timelike};
use novabar_core::{
    ActionOutcome, ConfigField, ConfigFieldKind, ConfigError, Health, UpdateContext, WidgetAction, UpdateTrigger, Widget, WidgetCategory, WidgetDescriptor,
    WidgetSize, WidgetView,
};
use novabar_core::registry::WidgetFactory;
use serde::{Deserialize, Serialize};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "productivity.clock",
    name: "Clock",
    category: WidgetCategory::Productivity,
    description: "Local time and date, with progress through the day.",
    default_size: WidgetSize::Medium,
    icon: "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0 M12 7v5l3.2 2",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Clock::default()) };

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClockConfig {
    pub hour12: bool,
    pub show_seconds: bool,
}

#[derive(Debug, Default)]
pub struct Clock {
    config: ClockConfig,
    now: Option<DateTime<Local>>,
}

impl Clock {
    fn time_text(&self, t: &DateTime<Local>) -> String {
        match (self.config.hour12, self.config.show_seconds) {
            (false, false) => t.format("%H:%M").to_string(),
            (false, true) => t.format("%H:%M:%S").to_string(),
            (true, false) => t.format("%-I:%M %p").to_string(),
            (true, true) => t.format("%-I:%M:%S %p").to_string(),
        }
    }
}

impl Widget for Clock {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        // A 1 s cadence is cheap; the host only re-renders when the text changes,
        // so without seconds the UI is touched once per minute.
        UpdateTrigger::Interval(Duration::from_secs(1))
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.now = Some(ctx.now);
    }

    fn view(&self) -> WidgetView {
        let Some(t) = self.now else {
            return WidgetView { title: "Clock".into(), health: Health::Pending, ..Default::default() };
        };
        let time = self.time_text(&t);
        // Day progress at minute resolution so the view only changes once a minute.
        let minutes = t.hour() * 60 + t.minute();
        WidgetView {
            compact: time.clone(),
            title: "Clock".into(),
            value: time,
            detail: t.format("%A, %-d %B").to_string(),
            progress: Some(minutes as f32 / (24.0 * 60.0)),
            health: Health::Normal,
            history: Vec::new(),
            body: novabar_core::WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        self.config = serde_json::from_value(config.clone())?;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("clock config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![
            ConfigField { key: "hour12", label: "12-hour time", kind: ConfigFieldKind::Bool },
            ConfigField { key: "show_seconds", label: "Show seconds", kind: ConfigFieldKind::Bool },
        ]
    }

    /// Clicking the clock card toggles seconds; the host persists the new config.
    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        match action {
            WidgetAction::Activate => {
                self.config.show_seconds = !self.config.show_seconds;
                ActionOutcome::CONFIG
            }
            _ => ActionOutcome::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use novabar_core::SystemSnapshot;

    fn at(h: u32, m: u32, s: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 30, h, m, s).single().unwrap()
    }

    fn view_at(clock: &mut Clock, t: DateTime<Local>) -> WidgetView {
        let snap = SystemSnapshot::default();
        clock.update(&UpdateContext { now: t, system: &snap });
        clock.view()
    }

    #[test]
    fn pending_before_first_update() {
        assert_eq!(Clock::default().view().health, Health::Pending);
    }

    #[test]
    fn formats_24h_and_date() {
        let mut c = Clock::default();
        let v = view_at(&mut c, at(14, 5, 9));
        assert_eq!(v.compact, "14:05");
        assert_eq!(v.detail, "Monday, 30 November");
        let p = v.progress.unwrap();
        assert!((p - (14.0 * 60.0 + 5.0) / 1440.0).abs() < 1e-6);
    }

    #[test]
    fn formats_12h_with_seconds() {
        let mut c = Clock::default();
        c.configure(&serde_json::json!({"hour12": true, "show_seconds": true})).unwrap();
        assert_eq!(view_at(&mut c, at(14, 5, 9)).compact, "2:05:09 PM");
        assert_eq!(c.config(), serde_json::json!({"hour12": true, "show_seconds": true}));
    }

    #[test]
    fn view_is_stable_within_a_minute_without_seconds() {
        let mut c = Clock::default();
        let a = view_at(&mut c, at(9, 0, 1));
        let b = view_at(&mut c, at(9, 0, 59));
        assert_eq!(a, b, "no re-render needed within the same minute");
    }

    #[test]
    fn activate_toggles_seconds() {
        let mut c = Clock::default();
        assert_eq!(c.on_action(&WidgetAction::Activate), ActionOutcome::CONFIG);
        assert_eq!(view_at(&mut c, at(8, 1, 2)).compact, "08:01:02");
        assert_eq!(c.config()["show_seconds"], serde_json::json!(true));
    }

    #[test]
    fn rejects_bad_config() {
        let mut c = Clock::default();
        assert!(c.configure(&serde_json::json!({"hour12": "yes"})).is_err());
        assert!(c.configure(&serde_json::json!({"unknown": true})).is_err());
    }
}
