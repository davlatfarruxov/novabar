//! GPU usage widget (busiest engine, like Task Manager) with VRAM in use.

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    format, ConfigError, ConfigField, History, MemoryInfo, Metric, UpdateContext, UpdateTrigger,
    Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};

use crate::{pending_view, unsupported_view, usage_health, Thresholds};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.gpu",
    name: "GPU Usage",
    category: WidgetCategory::System,
    description: "Graphics load (busiest engine) and video memory in use.",
    default_size: WidgetSize::Medium,
    icon: "M3.5 7h17v10h-17z M7 10.5h6v3H7z M16 10.5h1.5 M16 13.5h1.5 M6 17v2.5 M10 17v2.5 M14 17v2.5",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Gpu::default()) };

#[derive(Debug)]
pub struct Gpu {
    thresholds: Thresholds,
    usage: Metric<f32>,
    name: Option<String>,
    memory: Metric<MemoryInfo>,
    history: History,
}

impl Default for Gpu {
    fn default() -> Self {
        Self {
            thresholds: Thresholds::default(),
            usage: Metric::Pending,
            name: None,
            memory: Metric::Pending,
            history: History::new(40),
        }
    }
}

/// "NVIDIA GeForce RTX 4070 Laptop GPU" -> "GeForce RTX 4070 Laptop GPU".
fn short_name(name: &str) -> &str {
    for vendor in ["NVIDIA ", "AMD ", "Intel(R) ", "Intel "] {
        if let Some(rest) = name.strip_prefix(vendor) {
            return rest;
        }
    }
    name
}

impl Widget for Gpu {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.usage = ctx.system.gpu_percent;
        self.name = ctx.system.gpu_name.clone();
        self.memory = ctx.system.gpu_memory;
        if let Metric::Value(v) = self.usage {
            self.history.push(v / 100.0);
        }
    }

    fn view(&self) -> WidgetView {
        match self.usage {
            Metric::Value(v) => {
                let mut detail = Vec::new();
                if let Metric::Value(m) = self.memory {
                    detail.push(format!("{} / {}", format::bytes(m.used_bytes), format::bytes(m.total_bytes)));
                }
                if let Some(n) = &self.name {
                    detail.push(short_name(n).to_owned());
                }
                WidgetView {
                    compact: format::percent(v),
                    title: "GPU".into(),
                    value: format::percent(v),
                    detail: detail.join(" · "),
                    progress: Some(v / 100.0),
                    health: usage_health(v, self.thresholds.warn, self.thresholds.critical),
                    history: self.history.to_vec(),
                    body: WidgetBody::Metric,
                }
            }
            Metric::Pending => pending_view("GPU"),
            Metric::Unsupported => unsupported_view("GPU", "No GPU counters"),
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
    use novabar_core::{Health, SystemSnapshot};

    #[test]
    fn shows_usage_memory_and_name() {
        let mut w = Gpu::default();
        let gib = 1u64 << 30;
        let snap = SystemSnapshot {
            gpu_percent: Metric::Value(42.0),
            gpu_name: Some("NVIDIA GeForce RTX 4070".into()),
            gpu_memory: Metric::Value(MemoryInfo { used_bytes: 2 * gib, total_bytes: 8 * gib }),
            ..Default::default()
        };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        let v = w.view();
        assert_eq!(v.compact, "42%");
        assert_eq!(v.detail, "2.0 GB / 8.0 GB · GeForce RTX 4070");
        assert_eq!(v.health, Health::Normal);
    }

    #[test]
    fn unsupported_is_not_zero() {
        let mut w = Gpu::default();
        let snap = SystemSnapshot { gpu_percent: Metric::Unsupported, ..Default::default() };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        assert_eq!(w.view().health, Health::Unsupported);
        assert_eq!(w.view().compact, "n/a");
        assert!(w.view().history.is_empty());
    }
}
