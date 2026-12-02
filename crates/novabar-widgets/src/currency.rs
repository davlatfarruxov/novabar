//! Currency exchange-rate widget (ECB reference rates via Frankfurter).

use std::time::Duration;

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ConfigError, ConfigField, ConfigFieldKind, DataRequest, DataResult, Health, UpdateContext,
    UpdateTrigger, Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
use novabar_integrations::providers::currency::{valid_code, CurrencyData};
use serde::{Deserialize, Serialize};

use crate::Remote;

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "internet.currency",
    name: "Currency",
    category: WidgetCategory::Internet,
    description: "Exchange rate between two currencies. European Central Bank reference rates (updated each working day) via Frankfurter.",
    default_size: WidgetSize::Medium,
    icon: "M4 7.5h13l-3-3 M20 16.5H7l3 3",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Currency::default()) };

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CurrencyConfig {
    pub base: String,
    pub quote: String,
}

impl Default for CurrencyConfig {
    fn default() -> Self {
        Self { base: "USD".into(), quote: "EUR".into() }
    }
}

#[derive(Debug, Default)]
pub struct Currency {
    config: CurrencyConfig,
    remote: Remote<CurrencyData>,
}

/// Show more decimals for small rates (e.g. 0.000064 BTC-like cases).
fn format_rate(r: f64) -> String {
    if r >= 100.0 {
        format!("{r:.2}")
    } else if r >= 1.0 {
        format!("{r:.4}")
    } else {
        format!("{r:.5}")
    }
}

impl Widget for Currency {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        let title = format!("{} → {}", self.config.base, self.config.quote);
        let Some(c) = &self.remote.data else {
            return self.remote.placeholder(&title, "Fetching rate…");
        };
        let date = chrono::NaiveDate::parse_from_str(&c.date, "%Y-%m-%d")
            .map(|d| d.format("%-d %b").to_string())
            .unwrap_or_else(|_| c.date.clone());
        WidgetView {
            compact: format!("{} {}", format_rate(c.rate), c.quote),
            title,
            value: format_rate(c.rate),
            detail: format!("{}{}", novabar_core::t!("1 {} in {} · ECB {}", c.base, c.quote, date), self.remote.stale_note()),
            progress: None,
            health: Health::Normal,
            history: Vec::new(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let mut c: CurrencyConfig = serde_json::from_value(config.clone())?;
        c.base = c.base.trim().to_ascii_uppercase();
        c.quote = c.quote.trim().to_ascii_uppercase();
        if !valid_code(&c.base) || !valid_code(&c.quote) {
            return Err(ConfigError::Invalid("use 3-letter currency codes such as USD".into()));
        }
        if c != self.config {
            self.remote = Remote::default();
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(&self.config).expect("currency config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![
            ConfigField { key: "base", label: "From", kind: ConfigFieldKind::Text { placeholder: "USD", max_len: 3 } },
            ConfigField { key: "quote", label: "To", kind: ConfigFieldKind::Text { placeholder: "EUR", max_len: 3 } },
        ]
    }

    fn data_request(&self) -> Option<DataRequest> {
        Some(DataRequest {
            provider: "currency",
            params: serde_json::json!({ "base": self.config.base, "quote": self.config.quote }),
            interval: Duration::from_secs(60 * 60),
            secret: None,
        })
    }

    fn on_data(&mut self, result: &DataResult) {
        self.remote.apply(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_view_and_validation() {
        let mut w = Currency::default();
        w.configure(&serde_json::json!({"base": "gbp", "quote": "jpy"})).unwrap();
        assert_eq!(w.data_request().unwrap().params, serde_json::json!({"base": "GBP", "quote": "JPY"}));
        w.on_data(&Ok(serde_json::json!({"base":"GBP","quote":"JPY","rate":191.234,"date":"2026-11-30"})));
        let v = w.view();
        assert_eq!((v.title.as_str(), v.value.as_str()), ("GBP → JPY", "191.23"));
        assert_eq!(v.detail, "1 GBP in JPY · ECB 30 Nov");
        assert!(w.configure(&serde_json::json!({"base": "pounds"})).is_err());
        assert_eq!(format_rate(0.91794), "0.91794");
    }
}
