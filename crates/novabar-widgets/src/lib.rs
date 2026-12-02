//! Built-in widgets.
//!
//! Each widget is an independent module exposing a `FACTORY`. The dock only
//! learns about them through [`register_builtin`], so adding a widget never
//! touches the dock itself.

mod account;
pub mod ai;
pub mod battery;
pub mod brightness;
pub mod calendar;
pub mod clock;
pub mod cpu;
pub mod currency;
pub mod deployment;
pub mod disk;
pub mod events;
pub mod git;
pub mod github;
pub mod gmail;
pub mod goals;
pub mod gpu;
pub mod media;
pub mod memory;
pub mod network;
pub mod notes;
pub mod spotify;
pub mod temperature;
mod timer;
pub mod timers;
pub mod todo;
pub mod uptime;
pub mod volume;
pub mod weather;
pub mod wifi;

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
    registry.register(brightness::FACTORY)?;
    registry.register(weather::FACTORY)?;
    registry.register(currency::FACTORY)?;
    registry.register(github::FACTORY)?;
    registry.register(deployment::FACTORY)?;
    registry.register(uptime::FACTORY)?;
    registry.register(git::FACTORY)?;
    registry.register(ai::ANTHROPIC_FACTORY)?;
    registry.register(ai::OPENAI_FACTORY)?;
    registry.register(ai::DEEPSEEK_FACTORY)?;
    registry.register(timers::POMODORO_FACTORY)?;
    registry.register(timers::STOPWATCH_FACTORY)?;
    registry.register(timers::COUNTDOWN_FACTORY)?;
    registry.register(goals::FACTORY)?;
    registry.register(wifi::FACTORY)?;
    registry.register(gmail::FACTORY)?;
    registry.register(events::FACTORY)?;
    registry.register(spotify::FACTORY)?;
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

/// State of a widget's external data.
///
/// After a transient failure (offline, rate limited) the last good data is
/// kept and shown as stale; after a configuration/credential failure it is
/// dropped, because stale numbers for the wrong account/place would mislead.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Remote<T> {
    pub data: Option<T>,
    pub error: Option<novabar_core::DataError>,
}

impl<T> Default for Remote<T> {
    fn default() -> Self {
        Self { data: None, error: None }
    }
}

impl<T: serde::de::DeserializeOwned> Remote<T> {
    pub fn apply(&mut self, result: &novabar_core::DataResult) {
        match result {
            Ok(v) => match serde_json::from_value::<T>(v.clone()) {
                Ok(d) => {
                    self.data = Some(d);
                    self.error = None;
                }
                Err(e) => self.error = Some(novabar_core::DataError::Invalid(e.to_string())),
            },
            Err(e) => {
                if !e.is_transient() {
                    self.data = None;
                }
                self.error = Some(e.clone());
            }
        }
    }

    /// " · offline" style suffix when showing stale data.
    pub fn stale_note(&self) -> &'static str {
        match (&self.data, &self.error) {
            (Some(_), Some(novabar_core::DataError::RateLimited { .. })) => novabar_core::t!(" · rate limited"),
            (Some(_), Some(_)) => novabar_core::t!(" · offline"),
            _ => "",
        }
    }

    /// The card to show when there is no data: waiting or the error.
    pub fn placeholder(&self, title: &str, waiting: &str) -> novabar_core::WidgetView {
        use novabar_core::{DataError, Health, WidgetView};
        match &self.error {
            None => WidgetView {
                compact: "…".into(),
                title: title.into(),
                value: "…".into(),
                detail: waiting.into(),
                health: Health::Pending,
                ..Default::default()
            },
            Some(e) => WidgetView {
                compact: match e {
                    DataError::NotConfigured(_) | DataError::MissingSecret(_) => "Set up".into(),
                    DataError::Unauthorized => "Key?".into(),
                    _ => "Offline".into(),
                },
                title: title.into(),
                value: "–".into(),
                detail: e.summary(),
                health: if matches!(e, DataError::Unauthorized) { Health::Warning } else { Health::Unsupported },
                ..Default::default()
            },
        }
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
        assert_eq!(r.catalog().len(), 32);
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
