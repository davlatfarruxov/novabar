//! GitHub activity: unread notifications and pull requests awaiting your review.

use std::time::Duration;

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ConfigError, ConfigField, ConfigFieldKind, DataRequest, DataResult, Health, UpdateContext,
    UpdateTrigger, Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
use novabar_integrations::providers::github::NotificationsData;

use crate::Remote;

pub const GITHUB_ICON: &str = "M9 19c-4.5 1.4-4.5-2.2-6.3-2.7 M15 21v-3.5c0-1 .1-1.4-.5-2c2.8-.3 5.5-1.4 5.5-6a4.6 4.6 0 0 0-1.3-3.2a4.2 4.2 0 0 0-.1-3.2s-1.1-.3-3.5 1.3a12 12 0 0 0-6.2 0C6.5 2.8 5.4 3.1 5.4 3.1a4.2 4.2 0 0 0-.1 3.2A4.6 4.6 0 0 0 4 9.5c0 4.6 2.7 5.7 5.5 6c-.6.6-.6 1.2-.5 2V21";

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "developer.github",
    name: "GitHub Activity",
    category: WidgetCategory::Developer,
    description: "Unread notifications and pull requests waiting for your review. Needs a GitHub token (stored in Windows Credential Manager).",
    default_size: WidgetSize::Medium,
    icon: GITHUB_ICON,
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(GitHub::default()) };

pub(crate) fn token_field() -> ConfigField {
    ConfigField {
        key: "github_token",
        label: "GitHub token",
        kind: ConfigFieldKind::Secret { hint: "Fine-grained token with Notifications (read)" },
    }
}

#[derive(Debug, Default)]
pub struct GitHub {
    remote: Remote<NotificationsData>,
}

impl Widget for GitHub {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        let Some(d) = &self.remote.data else {
            return self.remote.placeholder("GitHub", "Checking notifications…");
        };
        let unread = if d.unread_capped { format!("{}+", d.unread) } else { d.unread.to_string() };
        let reviews = match d.review_requests {
            0 => novabar_core::t!("no reviews requested").to_owned(),
            n => novabar_core::tn!("{} review requested", "{} reviews requested", n),
        };
        WidgetView {
            compact: if d.review_requests > 0 { format!("{unread} · {} PR", d.review_requests) } else { unread.clone() },
            title: "GitHub".into(),
            value: unread,
            detail: format!("{}{}", novabar_core::t!("unread · {}", reviews), self.remote.stale_note()),
            progress: None,
            health: if d.review_requests > 0 { Health::Warning } else { Health::Normal },
            history: Vec::new(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        match config {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Object(m) if m.is_empty() => Ok(()),
            _ => Err(ConfigError::Invalid("GitHub widget has no options besides its token".into())),
        }
    }

    fn config(&self) -> serde_json::Value {
        serde_json::Value::Null
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![token_field()]
    }

    fn data_request(&self) -> Option<DataRequest> {
        Some(DataRequest {
            provider: "github",
            params: serde_json::Value::Null,
            interval: Duration::from_secs(120),
            secret: Some("github_token"),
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
    fn counts_and_missing_token() {
        let mut w = GitHub::default();
        assert_eq!(w.data_request().unwrap().secret, Some("github_token"));
        w.on_data(&Err(DataError::MissingSecret("github".into())));
        assert_eq!((w.view().compact.as_str(), w.view().detail.as_str()), ("Set up", "Add your key in Customize"));
        w.on_data(&Ok(serde_json::json!({"unread": 50, "unread_capped": true, "review_requests": 2})));
        let v = w.view();
        assert_eq!((v.compact.as_str(), v.detail.as_str()), ("50+ · 2 PR", "unread · 2 reviews requested"));
        assert_eq!(v.health, Health::Warning);
        w.on_data(&Err(DataError::Unauthorized));
        assert_eq!(w.view().health, Health::Warning);
        assert_eq!(w.view().value, "–", "no stale counts after the token was rejected");
    }
}
