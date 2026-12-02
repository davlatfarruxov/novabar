//! Gmail: unread inbox count and the newest unread senders/subjects.
//! Uses the read-only `gmail.metadata` scope — message bodies are never accessible.

use std::time::Duration;

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, ConfigError, ConfigField, ConfigFieldKind, DataRequest, DataResult, Health, ListItem, ListView,
    UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize,
    WidgetView,
};
use novabar_integrations::oauth::GMAIL;
use novabar_integrations::providers::google::GmailData;
use serde::{Deserialize, Serialize};

use crate::account::{clip, connect_view, google_fields, needs_connect, on_connect};
use crate::Remote;

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "internet.gmail",
    name: "Gmail",
    category: WidgetCategory::Internet,
    description: "Unread inbox count and the latest unread senders and subjects. Signs in with Google (read-only, no message bodies).",
    default_size: WidgetSize::Large,
    icon: "M3.5 6.5h17v11h-17z M3.5 6.5l8.5 6.5l8.5-6.5",
};

pub const FACTORY: WidgetFactory = WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Gmail::default()) };

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GmailConfig {
    /// Show senders and subjects (turn off when screen-sharing).
    pub show_messages: bool,
}

impl Default for GmailConfig {
    fn default() -> Self {
        Self { show_messages: true }
    }
}

#[derive(Debug, Default)]
pub struct Gmail {
    config: GmailConfig,
    remote: Remote<GmailData>,
}

impl Widget for Gmail {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        if needs_connect(self.remote.error.as_ref()) {
            return connect_view("Gmail", "Google", self.remote.error.as_ref());
        }
        let Some(d) = &self.remote.data else { return self.remote.placeholder("Gmail", "Checking your inbox…") };
        let detail = format!("{}{}", novabar_core::t!("{} unread", d.unread), self.remote.stale_note());
        let body = if self.config.show_messages {
            WidgetBody::List(ListView {
                items: d
                    .recent
                    .iter()
                    .enumerate()
                    .map(|(i, m)| ListItem {
                        id: i as i32,
                        text: m.subject.clone(),
                        done: false,
                        secondary: clip(&m.from, 14),
                    })
                    .collect(),
                placeholder: "Inbox zero".into(),
                can_add: false,
                readonly: true,
            })
        } else {
            WidgetBody::Metric
        };
        WidgetView {
            compact: d.unread.to_string(),
            title: "Gmail".into(),
            value: d.unread.to_string(),
            detail,
            health: Health::Normal,
            body,
            ..Default::default()
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        self.config = match config {
            serde_json::Value::Null => GmailConfig::default(),
            c => serde_json::from_value(c.clone())?,
        };
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("gmail config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        let mut f = vec![ConfigField { key: "show_messages", label: "Show senders and subjects", kind: ConfigFieldKind::Bool }];
        f.extend(google_fields(GMAIL.account));
        f
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        on_connect(action, GMAIL.account).unwrap_or(ActionOutcome::NONE)
    }

    fn data_request(&self) -> Option<DataRequest> {
        Some(DataRequest {
            provider: "gmail",
            params: serde_json::json!({ "show_messages": self.config.show_messages }),
            interval: Duration::from_secs(120),
            secret: Some(GMAIL.account),
        })
    }

    fn on_data(&mut self, result: &DataResult) {
        self.remote.apply(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use novabar_core::{AccountAction, DataError};

    #[test]
    fn connect_then_inbox() {
        let mut w = Gmail::default();
        w.on_data(&Err(DataError::MissingSecret(GMAIL.account.into())));
        let v = w.view();
        assert_eq!(v.compact, "Connect");
        assert!(matches!(v.body, WidgetBody::Controls(_)));
        let o = w.on_action(&WidgetAction::Named("connect".into()));
        assert_eq!(o.account, Some(AccountAction::Connect("google_gmail_oauth")));

        w.on_data(&Ok(serde_json::json!({"unread": 3, "recent": [{"from": "Ada Lovelace", "subject": "Lunch?"}]})));
        let v = w.view();
        assert_eq!((v.compact.as_str(), v.detail.as_str()), ("3", "3 unread"));
        let WidgetBody::List(l) = v.body else { panic!() };
        assert!(l.readonly && !l.can_add);
        assert_eq!((l.items[0].secondary.as_str(), l.items[0].text.as_str()), ("Ada Lovelace", "Lunch?"));

        w.configure(&serde_json::json!({"show_messages": false})).unwrap();
        assert_eq!(w.data_request().unwrap().params["show_messages"], false);
        assert!(matches!(w.view().body, WidgetBody::Metric));

        w.on_data(&Err(DataError::Unauthorized));
        assert_eq!(w.view().compact, "Connect", "revoked access asks to reconnect");
    }

    #[test]
    fn schema_has_client_and_account() {
        let keys: Vec<_> = Gmail::default().config_schema().iter().map(|f| f.key).collect();
        assert_eq!(keys, ["show_messages", "google_client_id", "google_client_secret", "google_gmail_oauth"]);
    }
}
