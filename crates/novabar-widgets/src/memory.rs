//! Physical memory (RAM) usage widget.

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    format, ConfigError, ConfigField, Health, History, MemoryInfo, Metric, UpdateContext, UpdateTrigger,
    Widget, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};

use crate::{usage_health, Thresholds};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.memory",
    name: "RAM Usage",
    category: WidgetCategory::System,
    description: "Physical memory in use versus installed.",
    default_size: WidgetSize::Medium,
    icon: "M3.5 7h17v9h-17z M7.5 10v3 M11 10v3 M14.5 10v3 M6.5 16v3 M10 16v3 M14 16v3 M17.5 16v3",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Memory::default()) };

#[derive(Debug)]
pub struct Memory {
    thresholds: Thresholds,
    info: Metric<MemoryInfo>,
    history: History,
}

impl Default for Memory {
    fn default() -> Self {
        Self { thresholds: Thresholds::default(), info: Metric::Pending, history: History::new(40) }
    }
}

impl Widget for Memory {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.info = ctx.system.memory;
        if let Metric::Value(m) = self.info {
            self.history.push(m.fraction());
        }
    }

    fn view(&self) -> WidgetView {
        match self.info {
            Metric::Value(m) => {
                let pct = m.fraction() * 100.0;
                WidgetView {
                    compact: format::percent(pct),
                    title: "Memory".into(),
                    value: format::bytes(m.used_bytes),
                    detail: novabar_core::t!("of {} · {}", format::bytes(m.total_bytes), format::percent(pct)),
                    progress: Some(m.fraction()),
                    health: usage_health(pct, self.thresholds.warn, self.thresholds.critical),
                    history: self.history.to_vec(),
                    body: novabar_core::WidgetBody::Metric,
                }
            }
            Metric::Pending => WidgetView {
                compact: "–".into(),
                title: "Memory".into(),
                value: "–".into(),
                detail: "Measuring…".into(),
                health: Health::Pending,
                ..Default::default()
            },
            Metric::Unsupported => WidgetView {
                compact: "n/a".into(),
                title: "Memory".into(),
                value: "n/a".into(),
                detail: "Not exposed on this device".into(),
                health: Health::Unsupported,
                ..Default::default()
            },
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        self.thresholds = Thresholds::parse(config)?;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.thresholds).expect("thresholds serialize")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        Thresholds::schema()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;
    use novabar_core::SystemSnapshot;

    #[test]
    fn shows_used_of_total() {
        let mut w = Memory::default();
        let gib = 1024 * 1024 * 1024;
        let snap = SystemSnapshot {
            memory: Metric::Value(MemoryInfo { used_bytes: 12 * gib, total_bytes: 16 * gib }),
            ..Default::default()
        };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        let v = w.view();
        assert_eq!(v.compact, "75%");
        assert_eq!(v.value, "12.0 GB");
        assert_eq!(v.detail, "of 16.0 GB · 75%");
        assert_eq!(v.health, Health::Warning);
        assert_eq!(v.history, vec![0.75]);
    }
}
