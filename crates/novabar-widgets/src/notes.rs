//! Notes widget: a quick scratchpad, saved locally as you type.

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, ConfigError, Health, TextView, UpdateContext, UpdateTrigger, Widget,
    WidgetAction, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
use serde::{Deserialize, Serialize};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "productivity.notes",
    name: "Notes",
    category: WidgetCategory::Productivity,
    description: "A scratchpad that saves as you type. Stored only on this PC.",
    default_size: WidgetSize::Large,
    icon: "M6 3.5h9l3.5 3.5v13.5H6z M15 3.5V7h3.5 M9 11h6.5 M9 14h6.5 M9 17h4",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Notes::default()) };

/// Generous for a scratchpad, small enough to keep the dock responsive.
pub const MAX_CHARS: usize = 10_000;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NotesState {
    text: String,
}

#[derive(Debug, Default)]
pub struct Notes {
    text: String,
}

/// Truncate to at most `max` characters on a char boundary.
fn clamp_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

impl Widget for Notes {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(std::time::Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        let first_line = self.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        let words = self.text.split_whitespace().count();
        WidgetView {
            compact: if first_line.is_empty() {
                "Note".into()
            } else {
                clamp_chars(first_line, 14) + if first_line.chars().count() > 14 { "…" } else { "" }
            },
            title: "Notes".into(),
            value: String::new(),
            detail: match words {
                0 => "Empty".into(),
                1 => "1 word".into(),
                n => format!("{n} words"),
            },
            progress: None,
            health: Health::Normal,
            history: Vec::new(),
            body: WidgetBody::Text(TextView {
                text: self.text.clone(),
                placeholder: "Type a note…".into(),
                max_chars: MAX_CHARS,
            }),
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        match config {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Object(m) if m.is_empty() => Ok(()),
            _ => Err(ConfigError::Invalid("notes widget takes no options".into())),
        }
    }

    fn config(&self) -> serde_json::Value {
        serde_json::Value::Null
    }

    fn state(&self) -> Option<serde_json::Value> {
        serde_json::to_value(NotesState { text: self.text.clone() }).ok()
    }

    fn restore_state(&mut self, state: &serde_json::Value) -> Result<(), ConfigError> {
        let s: NotesState = serde_json::from_value(state.clone())?;
        self.text = clamp_chars(&s.text, MAX_CHARS);
        Ok(())
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        match action {
            WidgetAction::SetText(t) => {
                let t = clamp_chars(t, MAX_CHARS);
                if t == self.text {
                    return ActionOutcome::NONE;
                }
                self.text = t;
                ActionOutcome::STATE
            }
            _ => ActionOutcome::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_produce_state_and_compact_preview() {
        let mut n = Notes::default();
        assert_eq!(n.view().compact, "Note");
        assert_eq!(n.on_action(&WidgetAction::SetText("\n  Buy milk and bread today\nmore".into())), ActionOutcome::STATE);
        assert_eq!(n.view().compact, "Buy milk and b…");
        assert_eq!(n.view().detail, "6 words");
        assert_eq!(n.on_action(&WidgetAction::SetText(n.text.clone())), ActionOutcome::NONE, "unchanged text");

        let saved = n.state().unwrap();
        let mut restored = Notes::default();
        restored.restore_state(&saved).unwrap();
        assert_eq!(restored.text, n.text);
    }

    #[test]
    fn enforces_limits_and_validates_state() {
        let mut n = Notes::default();
        n.on_action(&WidgetAction::SetText("é".repeat(MAX_CHARS + 50)));
        assert_eq!(n.text.chars().count(), MAX_CHARS);
        assert!(n.restore_state(&serde_json::json!({"text": 5})).is_err());
        assert!(n.restore_state(&serde_json::json!({"text": "a", "evil": 1})).is_err());
        assert!(n.configure(&serde_json::json!({"x": 1})).is_err());
    }
}
