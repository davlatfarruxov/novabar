//! Uptime monitor for websites, APIs and local dev servers.

use std::time::Duration;

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ConfigError, ConfigField, ConfigFieldKind, DataRequest, DataResult, Health, History,
    UpdateContext, UpdateTrigger, Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize,
    WidgetView,
};
use novabar_integrations::providers::uptime::{parse_targets, UptimeData};
use serde::{Deserialize, Serialize};

use crate::Remote;

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "developer.uptime",
    name: "Uptime Monitor",
    category: WidgetCategory::Developer,
    description: "Checks up to 6 URLs — websites, APIs or http://localhost dev servers — and shows status and response time.",
    default_size: WidgetSize::Medium,
    icon: "M3 12h4l2.5-6 5 12 2.5-6h4",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Uptime::default()) };

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UptimeConfig {
    /// Comma-separated URLs.
    pub targets: String,
    /// Seconds between checks.
    pub interval: u32,
}

impl Default for UptimeConfig {
    fn default() -> Self {
        Self { targets: String::new(), interval: 60 }
    }
}

#[derive(Debug)]
pub struct Uptime {
    config: UptimeConfig,
    remote: Remote<UptimeData>,
    latency: History,
}

impl Default for Uptime {
    fn default() -> Self {
        Self { config: UptimeConfig::default(), remote: Remote::default(), latency: History::new(30) }
    }
}

impl Widget for Uptime {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        if self.config.targets.trim().is_empty() {
            return WidgetView {
                compact: "Uptime".into(),
                title: "Uptime".into(),
                value: "–".into(),
                detail: "Add URLs in Customize".into(),
                health: Health::Unsupported,
                ..Default::default()
            };
        }
        let Some(d) = &self.remote.data else {
            return self.remote.placeholder("Uptime", "Checking…");
        };
        let total = d.results.len();
        let up = d.results.iter().filter(|r| r.up).count();
        let down: Vec<_> = d.results.iter().filter(|r| !r.up).collect();
        let latencies: Vec<u64> = d.results.iter().filter_map(|r| r.latency_ms).collect();
        let detail = match down.first() {
            Some(r) => format!("{}: {}", r.label, novabar_core::i18n::tr_str(r.error.as_deref().unwrap_or("down"))),
            None if !latencies.is_empty() => {
                novabar_core::t!("avg {} ms", latencies.iter().sum::<u64>() / latencies.len() as u64)
            }
            None => String::new(),
        };
        WidgetView {
            compact: novabar_core::t!("{}/{} up", up, total),
            title: "Uptime".into(),
            value: if down.is_empty() { novabar_core::t!("All up").into() } else { novabar_core::t!("{} down", down.len()) },
            detail: format!("{detail}{}", self.remote.stale_note()),
            progress: None,
            health: if down.is_empty() { Health::Normal } else { Health::Critical },
            history: self.latency.to_vec(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let mut c: UptimeConfig = serde_json::from_value(config.clone())?;
        c.targets = c.targets.trim().to_owned();
        if !c.targets.is_empty() {
            parse_targets(&c.targets).map_err(|e| ConfigError::Invalid(e.summary()))?;
        }
        if !(15..=3600).contains(&c.interval) {
            return Err(ConfigError::Invalid("interval must be 15-3600 seconds".into()));
        }
        if c.targets != self.config.targets {
            self.remote = Remote::default();
            self.latency = History::new(30);
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(&self.config).expect("uptime config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![
            ConfigField {
                key: "targets",
                label: "URLs (comma-separated)",
                kind: ConfigFieldKind::Text { placeholder: "https://example.com, http://localhost:3000", max_len: 1200 },
            },
            ConfigField { key: "interval", label: "Every (seconds)", kind: ConfigFieldKind::Number { min: 15.0, max: 3600.0, step: 15.0 } },
        ]
    }

    fn data_request(&self) -> Option<DataRequest> {
        (!self.config.targets.is_empty()).then(|| DataRequest {
            provider: "uptime",
            params: serde_json::json!({ "targets": self.config.targets }),
            interval: Duration::from_secs(self.config.interval as u64),
            secret: None,
        })
    }

    fn on_data(&mut self, result: &DataResult) {
        self.remote.apply(result);
        if let (Ok(_), Some(d)) = (result, &self.remote.data) {
            let ms: Vec<u64> = d.results.iter().filter_map(|r| r.latency_ms).collect();
            if !ms.is_empty() {
                // Sparkline of average latency, 0..1 over a 0-1000 ms scale.
                self.latency.push((ms.iter().sum::<u64>() as f32 / ms.len() as f32) / 1000.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_and_validation() {
        let mut w = Uptime::default();
        assert!(w.data_request().is_none());
        assert!(w.configure(&serde_json::json!({"targets": "http://example.com"})).is_err(), "plain http only for localhost");
        w.configure(&serde_json::json!({"targets": "https://a.com, http://localhost:3000", "interval": 30})).unwrap();
        assert_eq!(w.data_request().unwrap().interval, Duration::from_secs(30));
        w.on_data(&Ok(serde_json::json!({"results":[
            {"label":"a.com","up":true,"status":200,"latency_ms":120,"error":null},
            {"label":"localhost:3000","up":false,"status":null,"latency_ms":null,"error":"can't connect"}]})));
        let v = w.view();
        assert_eq!((v.compact.as_str(), v.value.as_str(), v.health), ("1/2 up", "1 down", Health::Critical));
        assert_eq!(v.detail, "localhost:3000: can't connect");
        assert_eq!(v.history.len(), 1);
    }
}
