//! Git repository status for a local folder.

use std::time::Duration;

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ConfigError, ConfigField, ConfigFieldKind, DataRequest, DataResult, Health, UpdateContext,
    UpdateTrigger, Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
use novabar_integrations::providers::git::GitStatus;
use serde::{Deserialize, Serialize};

use crate::Remote;

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "developer.git",
    name: "Git Repository",
    category: WidgetCategory::Developer,
    description: "Branch, changed files and ahead/behind for a local repository (uses your installed git; read-only).",
    default_size: WidgetSize::Medium,
    icon: "M6 3.5v11 M6 20.5a2 2 0 1 0 0-4a2 2 0 1 0 0 4 M18 9.5a2 2 0 1 0 0-4a2 2 0 1 0 0 4 M18 9.5c0 5-6 4-12 7",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Git::default()) };

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitConfig {
    pub path: String,
}

#[derive(Debug, Default)]
pub struct Git {
    config: GitConfig,
    remote: Remote<GitStatus>,
}

impl Widget for Git {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        if self.config.path.is_empty() {
            return WidgetView {
                compact: "Git".into(),
                title: "Git".into(),
                value: "–".into(),
                detail: "Choose a repository folder in Customize".into(),
                health: Health::Unsupported,
                ..Default::default()
            };
        }
        let Some(s) = &self.remote.data else {
            return self.remote.placeholder("Git", "Reading repository…");
        };
        let changed = s.staged + s.modified + s.untracked + s.conflicts;
        let mut parts = Vec::new();
        if s.conflicts > 0 {
            parts.push(novabar_core::tn!("{} conflict", "{} conflicts", s.conflicts));
        }
        if changed == 0 {
            parts.push("clean".to_owned());
        } else {
            parts.push(novabar_core::t!("{} changed", changed));
        }
        if s.upstream.is_some() {
            parts.push(format!("↑{} ↓{}", s.ahead, s.behind));
        }
        let branch = if s.detached { "detached HEAD".to_owned() } else { s.branch.clone() };
        WidgetView {
            compact: if changed > 0 { format!("{branch} ●{changed}") } else { branch.clone() },
            title: s.repo.clone(),
            value: branch,
            detail: format!("{}{}", parts.join(" · "), self.remote.stale_note()),
            progress: None,
            health: if s.conflicts > 0 { Health::Critical } else if s.behind > 0 { Health::Warning } else { Health::Normal },
            history: Vec::new(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let mut c: GitConfig = serde_json::from_value(config.clone())?;
        c.path = c.path.trim().trim_matches('"').to_owned();
        if c.path.len() > 1024 || c.path.chars().any(char::is_control) {
            return Err(ConfigError::Invalid("invalid folder path".into()));
        }
        if c != self.config {
            self.remote = Remote::default();
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(&self.config).expect("git config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![ConfigField {
            key: "path",
            label: "Repository folder",
            kind: ConfigFieldKind::Text { placeholder: "C:\\code\\my-project", max_len: 1024 },
        }]
    }

    fn data_request(&self) -> Option<DataRequest> {
        (!self.config.path.is_empty()).then(|| DataRequest {
            provider: "git_status",
            params: serde_json::json!({ "path": self.config.path }),
            interval: Duration::from_secs(15),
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
    fn status_view() {
        let mut w = Git::default();
        w.configure(&serde_json::json!({"path": "\"/home/me/app\""})).unwrap();
        assert_eq!(w.data_request().unwrap().params["path"], "/home/me/app");
        w.on_data(&Ok(serde_json::json!({"repo":"app","branch":"main","detached":false,"upstream":"origin/main","ahead":1,"behind":0,"staged":1,"modified":2,"untracked":0,"conflicts":0})));
        let v = w.view();
        assert_eq!((v.compact.as_str(), v.detail.as_str()), ("main ●3", "3 changed · ↑1 ↓0"));
        w.on_data(&Ok(serde_json::json!({"repo":"app","branch":"main","detached":false,"upstream":null,"ahead":0,"behind":0,"staged":0,"modified":0,"untracked":0,"conflicts":0})));
        assert_eq!(w.view().detail, "clean");
    }
}
