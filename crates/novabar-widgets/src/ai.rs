//! AI API spend widgets: Anthropic and OpenAI month-to-date cost (organization
//! admin APIs) and DeepSeek account balance.

use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use novabar_core::registry::WidgetFactory;
use novabar_core::{
    format, ConfigError, ConfigField, ConfigFieldKind, DataRequest, DataResult, Health,
    UpdateContext, UpdateTrigger, Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize,
    WidgetView,
};
use novabar_integrations::providers::ai::{BalanceData, CostData};
use serde::{Deserialize, Serialize};

use crate::Remote;

const SPARK: &str = "M12 3l1.8 5.4L19 10l-5.2 1.6L12 17l-1.8-5.4L5 10l5.2-1.6z M18.5 16l.7 2 2 .7-2 .7-.7 2-.7-2-2-.7 2-.7z";

pub static ANTHROPIC: WidgetDescriptor = WidgetDescriptor {
    kind: "ai.anthropic_usage",
    name: "Anthropic API Usage",
    category: WidgetCategory::Ai,
    description: "Month-to-date Claude API cost and tokens for your organization (Usage & Cost Analytics API). Needs an Admin API key; data can lag up to a few hours.",
    default_size: WidgetSize::Medium,
    icon: SPARK,
};

pub static OPENAI: WidgetDescriptor = WidgetDescriptor {
    kind: "ai.openai_costs",
    name: "OpenAI API Usage",
    category: WidgetCategory::Ai,
    description: "Month-to-date OpenAI API cost for your organization (Costs API). Needs an Admin key.",
    default_size: WidgetSize::Medium,
    icon: SPARK,
};

pub static DEEPSEEK: WidgetDescriptor = WidgetDescriptor {
    kind: "ai.deepseek_balance",
    name: "DeepSeek Balance",
    category: WidgetCategory::Ai,
    description: "Remaining DeepSeek API balance. Needs an API key.",
    default_size: WidgetSize::Small,
    icon: SPARK,
};

pub const ANTHROPIC_FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &ANTHROPIC, create: || Box::new(AiCost::new(Vendor::Anthropic)) };
pub const OPENAI_FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &OPENAI, create: || Box::new(AiCost::new(Vendor::OpenAi)) };
pub const DEEPSEEK_FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DEEPSEEK, create: || Box::new(Balance::default()) };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vendor {
    Anthropic,
    OpenAi,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CostConfig {
    /// Monthly budget in USD; 0 = no budget bar.
    pub budget: f64,
}

#[derive(Debug)]
pub struct AiCost {
    vendor: Vendor,
    config: CostConfig,
    remote: Remote<CostData>,
}

impl AiCost {
    pub fn new(vendor: Vendor) -> Self {
        Self { vendor, config: CostConfig::default(), remote: Remote::default() }
    }

    fn title(&self) -> &'static str {
        match self.vendor {
            Vendor::Anthropic => "Anthropic API",
            Vendor::OpenAi => "OpenAI API",
        }
    }
}

impl Widget for AiCost {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        match self.vendor {
            Vendor::Anthropic => &ANTHROPIC,
            Vendor::OpenAi => &OPENAI,
        }
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        let Some(d) = &self.remote.data else {
            return self.remote.placeholder(self.title(), "Loading usage…");
        };
        let mut detail = vec![novabar_core::t!("This month").to_owned()];
        if let Some(t) = d.tokens {
            detail.push(novabar_core::t!("{} tokens", format::count(t)));
        }
        if let Some(r) = d.refreshed_at.as_deref().and_then(|r| r.parse::<DateTime<Utc>>().ok()) {
            detail.push(novabar_core::t!("as of {}", r.with_timezone(&Local).format("%H:%M")));
        }
        let (progress, health) = if self.config.budget > 0.0 {
            let frac = (d.cost_usd / self.config.budget) as f32;
            let h = if frac >= 1.0 { Health::Critical } else if frac >= 0.8 { Health::Warning } else { Health::Normal };
            (Some(frac.min(1.0)), h)
        } else {
            (None, Health::Normal)
        };
        WidgetView {
            compact: format::usd(d.cost_usd),
            title: self.title().into(),
            value: format::usd(d.cost_usd),
            detail: format!("{}{}", detail.join(" · "), self.remote.stale_note()),
            progress,
            health,
            history: Vec::new(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let c: CostConfig = serde_json::from_value(config.clone())?;
        if !c.budget.is_finite() || !(0.0..=1_000_000.0).contains(&c.budget) {
            return Err(ConfigError::Invalid("budget must be 0-1,000,000".into()));
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("cost config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        let key = match self.vendor {
            Vendor::Anthropic => ConfigField {
                key: "anthropic_admin_key",
                label: "Admin API key",
                kind: ConfigFieldKind::Secret { hint: "sk-ant-admin… from Console → Settings → Admin keys" },
            },
            Vendor::OpenAi => ConfigField {
                key: "openai_admin_key",
                label: "Admin key",
                kind: ConfigFieldKind::Secret { hint: "Organization admin key" },
            },
        };
        vec![
            key,
            ConfigField { key: "budget", label: "Monthly budget ($)", kind: ConfigFieldKind::Number { min: 0.0, max: 100_000.0, step: 50.0 } },
        ]
    }

    fn data_request(&self) -> Option<DataRequest> {
        Some(match self.vendor {
            Vendor::Anthropic => DataRequest {
                provider: "anthropic_usage",
                params: serde_json::Value::Null,
                interval: Duration::from_secs(15 * 60),
                secret: Some("anthropic_admin_key"),
            },
            Vendor::OpenAi => DataRequest {
                provider: "openai_costs",
                params: serde_json::Value::Null,
                interval: Duration::from_secs(15 * 60),
                secret: Some("openai_admin_key"),
            },
        })
    }

    fn on_data(&mut self, result: &DataResult) {
        self.remote.apply(result);
    }
}

#[derive(Debug, Default)]
pub struct Balance {
    remote: Remote<BalanceData>,
}

fn money(currency: &str, v: f64) -> String {
    match currency {
        "USD" => format!("${v:.2}"),
        "CNY" => format!("¥{v:.2}"),
        other => format!("{v:.2} {other}"),
    }
}

impl Widget for Balance {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DEEPSEEK
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        let Some(d) = &self.remote.data else {
            return self.remote.placeholder("DeepSeek", "Loading balance…");
        };
        let Some(first) = d.balances.first() else {
            return WidgetView {
                compact: "–".into(),
                title: "DeepSeek".into(),
                value: "–".into(),
                detail: "No balance reported".into(),
                health: Health::Unsupported,
                ..Default::default()
            };
        };
        let value = money(&first.currency, first.total);
        WidgetView {
            compact: value.clone(),
            title: "DeepSeek".into(),
            value,
            detail: format!(
                "{}{}",
                novabar_core::i18n::tr(if d.available { "Available" } else { "Insufficient balance" }),
                self.remote.stale_note()
            ),
            progress: None,
            health: if d.available { Health::Normal } else { Health::Critical },
            history: Vec::new(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        match config {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Object(m) if m.is_empty() => Ok(()),
            _ => Err(ConfigError::Invalid("no options besides the API key".into())),
        }
    }

    fn config(&self) -> serde_json::Value {
        serde_json::Value::Null
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![ConfigField { key: "deepseek_api_key", label: "API key", kind: ConfigFieldKind::Secret { hint: "sk-… from platform.deepseek.com" } }]
    }

    fn data_request(&self) -> Option<DataRequest> {
        Some(DataRequest {
            provider: "deepseek_balance",
            params: serde_json::Value::Null,
            interval: Duration::from_secs(30 * 60),
            secret: Some("deepseek_api_key"),
        })
    }

    fn on_data(&mut self, result: &DataResult) {
        self.remote.apply(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use novabar_core::DataError;

    #[test]
    fn cost_budget_and_errors() {
        let mut w = AiCost::new(Vendor::Anthropic);
        assert_eq!(w.data_request().unwrap().secret, Some("anthropic_admin_key"));
        w.configure(&serde_json::json!({"budget": 500})).unwrap();
        w.on_data(&Ok(serde_json::json!({"period_start":"2026-12-01","cost_usd":412.8,"tokens":5590800,"requests":4210,"refreshed_at":null})));
        let v = w.view();
        assert_eq!((v.value.as_str(), v.detail.as_str()), ("$412.80", "This month · 5.6M tokens"));
        assert_eq!(v.health, Health::Warning, "82% of budget");
        w.on_data(&Err(DataError::Unauthorized));
        assert_eq!(w.view().detail, "Key rejected — check it in Customize");
        assert!(w.configure(&serde_json::json!({"budget": -1})).is_err());
        assert_eq!(AiCost::new(Vendor::OpenAi).id(), "ai.openai_costs");
    }

    #[test]
    fn deepseek_balance() {
        let mut w = Balance::default();
        w.on_data(&Ok(serde_json::json!({"available": false, "balances": [{"currency": "CNY", "total": 0.5}]})));
        let v = w.view();
        assert_eq!((v.value.as_str(), v.detail.as_str(), v.health), ("¥0.50", "Insufficient balance", Health::Critical));
    }
}
