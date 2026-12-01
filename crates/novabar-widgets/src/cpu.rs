//! CPU usage widget.

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    format, ConfigError, ConfigField, Health, History, Metric, UpdateContext, UpdateTrigger, Widget,
    WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};

use crate::{usage_health, Thresholds};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.cpu",
    name: "CPU Usage",
    category: WidgetCategory::System,
    description: "Total processor utilisation with a short history.",
    default_size: WidgetSize::Medium,
    icon: "M7 7h10v10H7z M10 10h4v4h-4z M9.5 3.5v3 M14.5 3.5v3 M9.5 17.5v3 M14.5 17.5v3 M3.5 9.5h3 M3.5 14.5h3 M17.5 9.5h3 M17.5 14.5h3",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Cpu::default()) };

const HISTORY: usize = 40;

#[derive(Debug)]
pub struct Cpu {
    thresholds: Thresholds,
    usage: Metric<f32>,
    cores: usize,
    history: History,
}

impl Default for Cpu {
    fn default() -> Self {
        Self {
            thresholds: Thresholds::default(),
            usage: Metric::Pending,
            cores: 0,
            history: History::new(HISTORY),
        }
    }
}

impl Widget for Cpu {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.usage = ctx.system.cpu_percent;
        self.cores = ctx.system.cpu_cores;
        if let Metric::Value(v) = self.usage {
            self.history.push(v / 100.0);
        }
    }

    fn view(&self) -> WidgetView {
        let cores = match self.cores {
            0 => String::new(),
            1 => "1 logical core".into(),
            n => format!("{n} logical cores"),
        };
        match self.usage {
            Metric::Value(v) => WidgetView {
                compact: format::percent(v),
                title: "CPU".into(),
                value: format::percent(v),
                detail: cores,
                progress: Some(v / 100.0),
                health: usage_health(v, self.thresholds.warn, self.thresholds.critical),
                history: self.history.to_vec(),
                body: novabar_core::WidgetBody::Metric,
            },
            Metric::Pending => WidgetView {
                compact: "–".into(),
                title: "CPU".into(),
                value: "–".into(),
                detail: "Measuring…".into(),
                health: Health::Pending,
                ..Default::default()
            },
            Metric::Unsupported => WidgetView {
                compact: "n/a".into(),
                title: "CPU".into(),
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

    fn feed(w: &mut Cpu, m: Metric<f32>) -> WidgetView {
        let snap = SystemSnapshot { cpu_percent: m, cpu_cores: 8, ..Default::default() };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        w.view()
    }

    #[test]
    fn pending_unsupported_and_value_are_distinct() {
        let mut w = Cpu::default();
        assert_eq!(feed(&mut w, Metric::Pending).health, Health::Pending);
        assert_eq!(feed(&mut w, Metric::Unsupported).health, Health::Unsupported);
        let v = feed(&mut w, Metric::Value(0.0));
        assert_eq!(v.compact, "0%", "a real zero is shown as zero");
        assert_eq!(v.health, Health::Normal);
        assert_eq!(v.detail, "8 logical cores");
    }

    #[test]
    fn thresholds_drive_health_and_history_grows() {
        let mut w = Cpu::default();
        w.configure(&serde_json::json!({"warn": 50, "critical": 70})).unwrap();
        assert_eq!(feed(&mut w, Metric::Value(55.0)).health, Health::Warning);
        let v = feed(&mut w, Metric::Value(71.0));
        assert_eq!(v.health, Health::Critical);
        assert_eq!(v.history, vec![0.55, 0.71]);
    }
}
