//! Deployment status: the latest GitHub Actions run of a repository.

use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use novabar_core::registry::WidgetFactory;
use novabar_core::{
    format, ConfigError, ConfigField, ConfigFieldKind, DataRequest, DataResult, Health,
    UpdateContext, UpdateTrigger, Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize,
    WidgetView,
};
use novabar_integrations::providers::github::{valid_repo, RunData};
use serde::{Deserialize, Serialize};

use crate::Remote;

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "developer.deployment",
    name: "Deployment Status",
    category: WidgetCategory::Developer,
    description: "Latest GitHub Actions run for a repository and branch. Public repos work without a token.",
    default_size: WidgetSize::Medium,
    icon: "M12 3.5c3 1.8 4.5 4.6 4.5 8.5l-2 4h-5l-2-4c0-3.9 1.5-6.7 4.5-8.5z M12 9.5h.01 M9.5 16l-2 3.5 M14.5 16l2 3.5",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Deployment::default()) };

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DeployConfig {
    pub repo: String,
    pub branch: String,
}

#[derive(Debug, Default)]
pub struct Deployment {
    config: DeployConfig,
    remote: Remote<RunData>,
    now: Option<DateTime<Local>>,
}

impl Widget for Deployment {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        // Keeps "5m ago" current; the view only changes when the text does.
        UpdateTrigger::Interval(Duration::from_secs(30))
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.now = Some(ctx.now);
    }

    fn view(&self) -> WidgetView {
        if self.config.repo.is_empty() {
            return WidgetView {
                compact: "Deploys".into(),
                title: "Deployment".into(),
                value: "–".into(),
                detail: "Set a repository in Customize".into(),
                health: Health::Unsupported,
                ..Default::default()
            };
        }
        let title = self.config.repo.rsplit('/').next().unwrap_or(&self.config.repo).to_owned();
        let Some(r) = &self.remote.data else {
            return self.remote.placeholder(&title, "Checking workflow runs…");
        };
        let (value, health, mark) = match (r.status.as_str(), r.conclusion.as_deref()) {
            ("completed", Some("success")) => ("Passed", Health::Normal, "✓"),
            ("completed", Some("failure")) | ("completed", Some("timed_out")) => ("Failed", Health::Critical, "✗"),
            ("completed", Some("cancelled")) => ("Cancelled", Health::Warning, "–"),
            ("completed", Some("action_required")) => ("Needs action", Health::Warning, "!"),
            ("completed", Some(other)) => (if other == "skipped" { "Skipped" } else { "Done" }, Health::Normal, "·"),
            ("in_progress", _) => ("Running", Health::Normal, "●"),
            ("queued" | "waiting" | "requested" | "pending", _) => ("Queued", Health::Normal, "○"),
            _ => ("Unknown", Health::Unsupported, "?"),
        };
        let age = match (self.now, r.updated_at.parse::<DateTime<Utc>>()) {
            (Some(now), Ok(t)) => format!(" · {}", format::ago((now.with_timezone(&Utc) - t).num_seconds())),
            _ => String::new(),
        };
        WidgetView {
            compact: format!("{mark} {}", r.workflow),
            title,
            value: value.into(),
            detail: format!("{} #{} · {}{age}{}", r.workflow, r.run_number, r.branch, self.remote.stale_note()),
            progress: None,
            health,
            history: Vec::new(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let mut c: DeployConfig = serde_json::from_value(config.clone())?;
        c.repo = c.repo.trim().trim_start_matches("https://github.com/").trim_end_matches('/').to_owned();
        c.branch = c.branch.trim().to_owned();
        if !c.repo.is_empty() && !valid_repo(&c.repo) {
            return Err(ConfigError::Invalid("repository must look like owner/name".into()));
        }
        if c.branch.len() > 255 || c.branch.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
            return Err(ConfigError::Invalid("invalid branch name".into()));
        }
        if c != self.config {
            self.remote = Remote::default();
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(&self.config).expect("deploy config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![
            ConfigField { key: "repo", label: "Repository", kind: ConfigFieldKind::Text { placeholder: "owner/name", max_len: 140 } },
            ConfigField { key: "branch", label: "Branch (optional)", kind: ConfigFieldKind::Text { placeholder: "main", max_len: 255 } },
            crate::github::token_field(),
        ]
    }

    fn data_request(&self) -> Option<DataRequest> {
        (!self.config.repo.is_empty()).then(|| DataRequest {
            provider: "github_actions",
            params: serde_json::json!({ "repo": self.config.repo, "branch": self.config.branch }),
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
    use chrono::TimeZone;
    use novabar_core::SystemSnapshot;

    #[test]
    fn run_states_and_age() {
        let mut w = Deployment::default();
        w.configure(&serde_json::json!({"repo": "https://github.com/acme/app/", "branch": "main"})).unwrap();
        assert_eq!(w.data_request().unwrap().params["repo"], "acme/app");
        let snap = SystemSnapshot::default();
        let now = Utc.with_ymd_and_hms(2026, 12, 1, 10, 5, 0).unwrap().with_timezone(&Local);
        w.update(&UpdateContext { now, system: &snap });
        w.on_data(&Ok(serde_json::json!({"repo":"acme/app","workflow":"CI","branch":"main","event":"push","status":"completed","conclusion":"failure","run_number":812,"updated_at":"2026-12-01T10:00:00Z"})));
        let v = w.view();
        assert_eq!((v.title.as_str(), v.value.as_str(), v.health), ("app", "Failed", Health::Critical));
        assert_eq!(v.detail, "CI #812 · main · 5m ago");
        assert_eq!(v.compact, "✗ CI");
        assert!(w.configure(&serde_json::json!({"repo": "../../etc"})).is_err());
    }
}
