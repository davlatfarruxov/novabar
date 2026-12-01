//! CPU and GPU temperature widgets (one implementation, two kinds).

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ConfigError, ConfigField, ConfigFieldKind, Health, History, Metric, UpdateContext,
    UpdateTrigger, Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
use serde::{Deserialize, Serialize};

use crate::{pending_view, unsupported_view};

const THERMO: &str = "M10 5a2 2 0 0 1 4 0v8.5a4 4 0 1 1-4 0z M12 9v7";

pub static CPU_DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.cpu_temp",
    name: "CPU Temperature",
    category: WidgetCategory::System,
    description: "Processor package temperature, where the firmware exposes it.",
    default_size: WidgetSize::Small,
    icon: THERMO,
};

pub static GPU_DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.gpu_temp",
    name: "GPU Temperature",
    category: WidgetCategory::System,
    description: "Graphics core temperature (NVIDIA via NVML; AMD on Linux).",
    default_size: WidgetSize::Small,
    icon: THERMO,
};

pub const CPU_FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &CPU_DESCRIPTOR, create: || Box::new(Temperature::new(Source::Cpu)) };
pub const GPU_FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &GPU_DESCRIPTOR, create: || Box::new(Temperature::new(Source::Gpu)) };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Cpu,
    Gpu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[default]
    Celsius,
    Fahrenheit,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TempConfig {
    pub unit: Unit,
    /// Thresholds are always in °C.
    pub warn: f32,
    pub critical: f32,
}

impl Default for TempConfig {
    fn default() -> Self {
        Self { unit: Unit::Celsius, warn: 80.0, critical: 95.0 }
    }
}

#[derive(Debug)]
pub struct Temperature {
    source: Source,
    config: TempConfig,
    reading: Metric<f32>,
    history: History,
}

impl Temperature {
    pub fn new(source: Source) -> Self {
        Self { source, config: TempConfig::default(), reading: Metric::Pending, history: History::new(40) }
    }

    fn title(&self) -> &'static str {
        match self.source {
            Source::Cpu => "CPU temp",
            Source::Gpu => "GPU temp",
        }
    }

    fn format(&self, c: f32) -> String {
        match self.config.unit {
            Unit::Celsius => format!("{c:.0}°C"),
            Unit::Fahrenheit => format!("{:.0}°F", c * 9.0 / 5.0 + 32.0),
        }
    }
}

impl Widget for Temperature {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        match self.source {
            Source::Cpu => &CPU_DESCRIPTOR,
            Source::Gpu => &GPU_DESCRIPTOR,
        }
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.reading = match self.source {
            Source::Cpu => ctx.system.cpu_temp_c,
            Source::Gpu => ctx.system.gpu_temp_c,
        };
        if let Metric::Value(c) = self.reading {
            // Sparkline over a 20–110 °C span.
            self.history.push((c - 20.0) / 90.0);
        }
    }

    fn view(&self) -> WidgetView {
        match self.reading {
            Metric::Value(c) => {
                let health = if c >= self.config.critical {
                    Health::Critical
                } else if c >= self.config.warn {
                    Health::Warning
                } else {
                    Health::Normal
                };
                WidgetView {
                    compact: self.format(c),
                    title: self.title().into(),
                    value: self.format(c),
                    detail: match health {
                        Health::Critical => "Very hot".into(),
                        Health::Warning => "Running warm".into(),
                        _ => "Normal".into(),
                    },
                    progress: Some(((c - 20.0) / 90.0).clamp(0.0, 1.0)),
                    health,
                    history: self.history.to_vec(),
                    body: WidgetBody::Metric,
                }
            }
            Metric::Pending => pending_view(self.title()),
            Metric::Unsupported => unsupported_view(
                self.title(),
                match self.source {
                    Source::Cpu => "No sensor access",
                    Source::Gpu => "No GPU sensor",
                },
            ),
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let c: TempConfig = serde_json::from_value(config.clone())?;
        let ok = |v: f32| v.is_finite() && (30.0..=120.0).contains(&v);
        if !ok(c.warn) || !ok(c.critical) || c.warn > c.critical {
            return Err(ConfigError::Invalid("thresholds must satisfy 30 <= warn <= critical <= 120 °C".into()));
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("temp config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        let t = ConfigFieldKind::Number { min: 30.0, max: 120.0, step: 5.0 };
        vec![
            ConfigField {
                key: "unit",
                label: "Unit",
                kind: ConfigFieldKind::Choice(&[("celsius", "°C"), ("fahrenheit", "°F")]),
            },
            ConfigField { key: "warn", label: "Warm at (°C)", kind: t.clone() },
            ConfigField { key: "critical", label: "Hot at (°C)", kind: t },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;
    use novabar_core::SystemSnapshot;

    fn feed(w: &mut Temperature, cpu: Metric<f32>, gpu: Metric<f32>) -> WidgetView {
        let snap = SystemSnapshot { cpu_temp_c: cpu, gpu_temp_c: gpu, ..Default::default() };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        w.view()
    }

    #[test]
    fn reads_its_own_source_and_thresholds() {
        let mut cpu = Temperature::new(Source::Cpu);
        let v = feed(&mut cpu, Metric::Value(85.0), Metric::Value(40.0));
        assert_eq!((v.compact.as_str(), v.health), ("85°C", Health::Warning));
        let mut gpu = Temperature::new(Source::Gpu);
        assert_eq!(feed(&mut gpu, Metric::Value(85.0), Metric::Value(40.0)).compact, "40°C");
        assert_eq!(feed(&mut gpu, Metric::Value(85.0), Metric::Value(99.0)).health, Health::Critical);
        assert_eq!(gpu.id(), "system.gpu_temp");
    }

    #[test]
    fn fahrenheit_and_unsupported() {
        let mut w = Temperature::new(Source::Cpu);
        w.configure(&serde_json::json!({"unit": "fahrenheit"})).unwrap();
        assert_eq!(feed(&mut w, Metric::Value(100.0), Metric::Pending).compact, "212°F");
        assert_eq!(feed(&mut w, Metric::Unsupported, Metric::Pending).health, Health::Unsupported);
        assert!(w.configure(&serde_json::json!({"warn": 100, "critical": 90})).is_err());
    }
}
