//! Built-in widgets.
//!
//! Each widget is an independent module exposing a `FACTORY`. The dock only
//! learns about them through [`register_builtin`], so adding a widget never
//! touches the dock itself.

pub mod battery;
pub mod calendar;
pub mod clock;
pub mod cpu;
pub mod disk;
pub mod gpu;
pub mod media;
pub mod memory;
pub mod network;
pub mod notes;
pub mod temperature;
pub mod todo;
pub mod volume;

use novabar_core::{registry::RegistryError, WidgetInstanceSpec, WidgetRegistry, WidgetSize};

/// Register every built-in widget kind.
pub fn register_builtin(registry: &mut WidgetRegistry) -> Result<(), RegistryError> {
    registry.register(clock::FACTORY)?;
    registry.register(cpu::FACTORY)?;
    registry.register(memory::FACTORY)?;
    registry.register(network::FACTORY)?;
    registry.register(calendar::FACTORY)?;
    registry.register(notes::FACTORY)?;
    registry.register(todo::FACTORY)?;
    registry.register(gpu::FACTORY)?;
    registry.register(temperature::CPU_FACTORY)?;
    registry.register(temperature::GPU_FACTORY)?;
    registry.register(disk::FACTORY)?;
    registry.register(battery::FACTORY)?;
    registry.register(media::FACTORY)?;
    registry.register(volume::FACTORY)?;
    Ok(())
}

/// The layout a fresh install starts with.
pub fn default_layout() -> Vec<WidgetInstanceSpec> {
    [
        (clock::DESCRIPTOR.kind, WidgetSize::Medium),
        (cpu::DESCRIPTOR.kind, WidgetSize::Medium),
        (memory::DESCRIPTOR.kind, WidgetSize::Medium),
        (network::DESCRIPTOR.kind, WidgetSize::Medium),
        (todo::DESCRIPTOR.kind, WidgetSize::Large),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (kind, size))| WidgetInstanceSpec {
        instance_id: format!("{kind}#{i}"),
        kind: kind.to_owned(),
        size,
        visible: true,
        config: serde_json::Value::Null,
        state: None,
    })
    .collect()
}

/// Standard card for a metric that has not been sampled yet.
pub(crate) fn pending_view(title: &str) -> novabar_core::WidgetView {
    novabar_core::WidgetView {
        compact: "–".into(),
        title: title.into(),
        value: "–".into(),
        detail: "Measuring…".into(),
        health: novabar_core::Health::Pending,
        ..Default::default()
    }
}

/// Standard card for a metric this machine/OS does not expose. Never a fake 0.
pub(crate) fn unsupported_view(title: &str, why: &str) -> novabar_core::WidgetView {
    novabar_core::WidgetView {
        compact: "n/a".into(),
        title: title.into(),
        value: "n/a".into(),
        detail: why.into(),
        health: novabar_core::Health::Unsupported,
        ..Default::default()
    }
}

/// Map a usage percentage to a health level.
pub(crate) fn usage_health(percent: f32, warn: f32, critical: f32) -> novabar_core::Health {
    use novabar_core::Health;
    if percent >= critical {
        Health::Critical
    } else if percent >= warn {
        Health::Warning
    } else {
        Health::Normal
    }
}

/// Shared validated threshold config for usage widgets.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Thresholds {
    pub warn: f32,
    pub critical: f32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self { warn: 75.0, critical: 90.0 }
    }
}

impl Thresholds {
    pub(crate) fn schema() -> Vec<novabar_core::ConfigField> {
        use novabar_core::{ConfigField, ConfigFieldKind};
        let pct = ConfigFieldKind::Number { min: 0.0, max: 100.0, step: 5.0 };
        vec![
            ConfigField { key: "warn", label: "Warning at (%)", kind: pct.clone() },
            ConfigField { key: "critical", label: "Critical at (%)", kind: pct },
        ]
    }

    pub(crate) fn parse(value: &serde_json::Value) -> Result<Self, novabar_core::ConfigError> {
        let t: Thresholds = serde_json::from_value(value.clone())?;
        let ok = |v: f32| v.is_finite() && (0.0..=100.0).contains(&v);
        if !ok(t.warn) || !ok(t.critical) || t.warn > t.critical {
            return Err(novabar_core::ConfigError::Invalid(
                "thresholds must satisfy 0 <= warn <= critical <= 100".into(),
            ));
        }
        Ok(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_all_and_default_layout_is_valid() {
        let mut r = WidgetRegistry::new();
        register_builtin(&mut r).unwrap();
        for spec in default_layout() {
            assert!(r.create(&spec.kind, &spec.config).is_ok(), "{}", spec.kind);
        }
        assert_eq!(r.catalog().len(), 14);
    }

    #[test]
    fn thresholds_validation() {
        assert!(Thresholds::parse(&serde_json::json!({"warn": 50, "critical": 80})).is_ok());
        assert!(Thresholds::parse(&serde_json::json!({"warn": 90, "critical": 80})).is_err());
        assert!(Thresholds::parse(&serde_json::json!({"warn": -1})).is_err());
        assert!(Thresholds::parse(&serde_json::json!({"bogus": 1})).is_err());
        assert_eq!(Thresholds::parse(&serde_json::json!({})).unwrap(), Thresholds::default());
    }
}
