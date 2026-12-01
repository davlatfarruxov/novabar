//! Network throughput widget (all interfaces combined).

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    format, ConfigError, Health, Metric, NetworkRate, UpdateContext, UpdateTrigger, Widget,
    WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.network",
    name: "Network Speed",
    category: WidgetCategory::System,
    description: "Live download and upload throughput across all adapters.",
    default_size: WidgetSize::Medium,
    icon: "M8 19.5V5 M4.5 8.5L8 5l3.5 3.5 M16 4.5V19 M12.5 15.5L16 19l3.5-3.5",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Network::default()) };

const HISTORY: usize = 40;
/// Sparkline floor so an idle link does not render noise at full height.
const MIN_SCALE: f64 = 64.0 * 1024.0;

#[derive(Debug, Default)]
pub struct Network {
    rate: Metric<NetworkRate>,
    /// Raw rx+tx samples (bytes/s); normalised against the window max when viewed.
    raw: std::collections::VecDeque<f64>,
}

impl Widget for Network {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.rate = ctx.system.network;
        if let Metric::Value(r) = self.rate {
            if self.raw.len() == HISTORY {
                self.raw.pop_front();
            }
            self.raw.push_back(r.rx_bytes_per_sec + r.tx_bytes_per_sec);
        }
    }

    fn view(&self) -> WidgetView {
        match self.rate {
            Metric::Value(r) => {
                let max = self.raw.iter().copied().fold(MIN_SCALE, f64::max);
                WidgetView {
                    compact: format!("↓ {}", format::rate(r.rx_bytes_per_sec)),
                    title: "Network".into(),
                    value: format!("↓ {}", format::rate(r.rx_bytes_per_sec)),
                    detail: format!("↑ {}", format::rate(r.tx_bytes_per_sec)),
                    progress: None,
                    health: Health::Normal,
                    history: self.raw.iter().map(|v| (v / max) as f32).collect(),
                    body: novabar_core::WidgetBody::Metric,
                }
            }
            Metric::Pending => WidgetView {
                compact: "–".into(),
                title: "Network".into(),
                value: "–".into(),
                detail: "Measuring…".into(),
                health: Health::Pending,
                ..Default::default()
            },
            Metric::Unsupported => WidgetView {
                compact: "n/a".into(),
                title: "Network".into(),
                value: "n/a".into(),
                detail: "No adapters reported".into(),
                health: Health::Unsupported,
                ..Default::default()
            },
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        match config {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Object(m) if m.is_empty() => Ok(()),
            _ => Err(ConfigError::Invalid("network widget takes no options".into())),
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

    #[test]
    fn formats_rates_and_normalises_history() {
        let mut w = Network::default();
        for (rx, tx) in [(0.0, 0.0), (2.0 * 1024.0 * 1024.0, 512.0 * 1024.0)] {
            let snap = SystemSnapshot {
                network: Metric::Value(NetworkRate { rx_bytes_per_sec: rx, tx_bytes_per_sec: tx }),
                ..Default::default()
            };
            w.update(&UpdateContext { now: Local::now(), system: &snap });
        }
        let v = w.view();
        assert_eq!(v.compact, "↓ 2.0 MB/s");
        assert_eq!(v.detail, "↑ 512 KB/s");
        assert_eq!(v.history, vec![0.0, 1.0]);
    }

    #[test]
    fn rejects_options() {
        assert!(Network::default().configure(&serde_json::json!({"x": 1})).is_err());
        assert!(Network::default().configure(&serde_json::Value::Null).is_ok());
    }
}
