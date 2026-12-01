//! Battery widget.

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    BatteryInfo, ConfigError, Health, Metric, UpdateContext, UpdateTrigger, Widget, WidgetBody,
    WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};

use crate::{pending_view, unsupported_view};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.battery",
    name: "Battery",
    category: WidgetCategory::System,
    description: "Charge level and power source. Shows n/a on desktops without a battery.",
    default_size: WidgetSize::Small,
    icon: "M3.5 8h15v8h-15z M18.5 10.5h2v3h-2 M6 10.5v3 M9 10.5v3",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Battery::default()) };

#[derive(Debug, Default)]
pub struct Battery {
    info: Metric<BatteryInfo>,
}

impl Widget for Battery {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.info = ctx.system.battery;
    }

    fn view(&self) -> WidgetView {
        let b = match self.info {
            Metric::Value(b) => b,
            Metric::Pending => return pending_view("Battery"),
            Metric::Unsupported => return unsupported_view("Battery", "No battery in this PC"),
        };
        let status = if b.charging {
            "Charging"
        } else {
            match b.on_ac_power {
                Some(true) => "Plugged in",
                Some(false) => "On battery",
                None => "",
            }
        };
        let Some(pct) = b.percent else {
            return WidgetView {
                compact: status.into(),
                title: "Battery".into(),
                value: "–".into(),
                detail: status.into(),
                health: Health::Pending,
                ..Default::default()
            };
        };
        let discharging = b.on_ac_power == Some(false) && !b.charging;
        let health = match pct {
            0..=10 if discharging => Health::Critical,
            11..=20 if discharging => Health::Warning,
            _ => Health::Normal,
        };
        WidgetView {
            compact: format!("{pct}%{}", if b.charging { " ⚡" } else { "" }),
            title: "Battery".into(),
            value: format!("{pct}%"),
            detail: status.into(),
            progress: Some(pct as f32 / 100.0),
            health,
            history: Vec::new(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        match config {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Object(m) if m.is_empty() => Ok(()),
            _ => Err(ConfigError::Invalid("battery widget takes no options".into())),
        }
    }

    fn config(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;
    use novabar_core::SystemSnapshot;

    fn feed(info: Metric<BatteryInfo>) -> WidgetView {
        let mut w = Battery::default();
        let snap = SystemSnapshot { battery: info, ..Default::default() };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        w.view()
    }

    #[test]
    fn states() {
        let v = feed(Metric::Value(BatteryInfo { percent: Some(76), on_ac_power: Some(true), charging: true }));
        assert_eq!((v.compact.as_str(), v.detail.as_str()), ("76% ⚡", "Charging"));
        let low = feed(Metric::Value(BatteryInfo { percent: Some(8), on_ac_power: Some(false), charging: false }));
        assert_eq!((low.health, low.detail.as_str()), (Health::Critical, "On battery"));
        let plugged_low = feed(Metric::Value(BatteryInfo { percent: Some(8), on_ac_power: Some(true), charging: false }));
        assert_eq!(plugged_low.health, Health::Normal, "low but plugged in is fine");
        assert_eq!(feed(Metric::Unsupported).detail, "No battery in this PC");
    }
}
