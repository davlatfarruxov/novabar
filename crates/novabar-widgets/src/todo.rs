//! To-do widget: a short local checklist.

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, ConfigError, ConfigField, ConfigFieldKind, Health, ListItem, ListView,
    UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody, WidgetCategory,
    WidgetDescriptor, WidgetSize, WidgetView,
};
use serde::{Deserialize, Serialize};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "productivity.todo",
    name: "To-do",
    category: WidgetCategory::Productivity,
    description: "A short checklist. Press Enter to add, click to tick off.",
    default_size: WidgetSize::Large,
    icon: "M4 6.5l1.6 1.6L8.5 5 M4 12.5l1.6 1.6 2.9-3.1 M4 18.5l1.6 1.6 2.9-3.1 M11.5 7h8.5 M11.5 13h8.5 M11.5 19h8.5",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Todo::default()) };

pub const MAX_ITEMS: usize = 50;
pub const MAX_ITEM_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TodoItem {
    pub id: i32,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TodoState {
    items: Vec<TodoItem>,
    next_id: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TodoConfig {
    /// Drop finished items from the list instead of showing them struck through.
    pub hide_completed: bool,
}

#[derive(Debug, Default)]
pub struct Todo {
    config: TodoConfig,
    state: TodoState,
}

/// Normalise user input: single line, trimmed, length-limited.
fn clean(text: &str) -> Option<String> {
    let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let t: String = one_line.chars().take(MAX_ITEM_CHARS).collect();
    (!t.is_empty()).then_some(t)
}

impl Todo {
    fn open_count(&self) -> usize {
        self.state.items.iter().filter(|i| !i.done).count()
    }
}

impl Widget for Todo {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(std::time::Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        let open = self.open_count();
        let total = self.state.items.len();
        let items = self
            .state
            .items
            .iter()
            .filter(|i| !(self.config.hide_completed && i.done))
            .map(|i| ListItem { id: i.id, text: i.text.clone(), done: i.done, secondary: String::new() })
            .collect();
        WidgetView {
            compact: match open {
                0 if total > 0 => "All done".into(),
                0 => "To-do".into(),
                n => novabar_core::t!("{} to do", n),
            },
            title: "To-do".into(),
            value: String::new(),
            detail: novabar_core::t!("{} open · {} done", open, total - open),
            progress: (total > 0).then(|| (total - open) as f32 / total as f32),
            health: Health::Normal,
            history: Vec::new(),
            body: WidgetBody::List(ListView {
                items,
                placeholder: if total >= MAX_ITEMS { "List is full".into() } else { "Add a task…".into() },
                can_add: total < MAX_ITEMS,
                readonly: false,
            }),
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        self.config = serde_json::from_value(config.clone())?;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("todo config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![ConfigField { key: "hide_completed", label: "Hide completed tasks", kind: ConfigFieldKind::Bool }]
    }

    fn state(&self) -> Option<serde_json::Value> {
        serde_json::to_value(&self.state).ok()
    }

    fn restore_state(&mut self, state: &serde_json::Value) -> Result<(), ConfigError> {
        let mut s: TodoState = serde_json::from_value(state.clone())?;
        // Repair rather than trust: clean texts, drop empties/duplicates, cap size.
        let mut seen = std::collections::HashSet::new();
        s.items.retain_mut(|i| match clean(&i.text) {
            Some(t) if i.id >= 0 && seen.insert(i.id) => {
                i.text = t;
                true
            }
            _ => false,
        });
        s.items.truncate(MAX_ITEMS);
        let max_id = s.items.iter().map(|i| i.id).max().unwrap_or(-1);
        s.next_id = s.next_id.max(max_id + 1);
        self.state = s;
        Ok(())
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        match action {
            WidgetAction::AddItem(text) => {
                let Some(text) = clean(text) else { return ActionOutcome::NONE };
                if self.state.items.len() >= MAX_ITEMS || self.state.next_id == i32::MAX {
                    return ActionOutcome::NONE;
                }
                let id = self.state.next_id;
                self.state.next_id += 1;
                self.state.items.push(TodoItem { id, text, done: false });
                ActionOutcome::STATE
            }
            WidgetAction::ToggleItem(id) => match self.state.items.iter_mut().find(|i| i.id == *id) {
                Some(item) => {
                    item.done = !item.done;
                    ActionOutcome::STATE
                }
                None => ActionOutcome::NONE,
            },
            WidgetAction::RemoveItem(id) => {
                let before = self.state.items.len();
                self.state.items.retain(|i| i.id != *id);
                if self.state.items.len() != before {
                    ActionOutcome::STATE
                } else {
                    ActionOutcome::NONE
                }
            }
            _ => ActionOutcome::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(t: &Todo) -> Vec<(i32, String, bool)> {
        match t.view().body {
            WidgetBody::List(l) => l.items.into_iter().map(|i| (i.id, i.text, i.done)).collect(),
            _ => panic!("expected list"),
        }
    }

    #[test]
    fn add_toggle_remove() {
        let mut t = Todo::default();
        assert_eq!(t.view().compact, "To-do");
        assert_eq!(t.on_action(&WidgetAction::AddItem("  write   tests \n".into())), ActionOutcome::STATE);
        assert_eq!(t.on_action(&WidgetAction::AddItem("   ".into())), ActionOutcome::NONE, "blank ignored");
        t.on_action(&WidgetAction::AddItem("ship".into()));
        assert_eq!(items(&t), vec![(0, "write tests".into(), false), (1, "ship".into(), false)]);
        assert_eq!(t.view().compact, "2 to do");

        assert_eq!(t.on_action(&WidgetAction::ToggleItem(0)), ActionOutcome::STATE);
        assert_eq!(t.view().progress, Some(0.5));
        assert_eq!(t.on_action(&WidgetAction::ToggleItem(99)), ActionOutcome::NONE);

        t.configure(&serde_json::json!({"hide_completed": true})).unwrap();
        assert_eq!(items(&t).len(), 1);

        assert_eq!(t.on_action(&WidgetAction::RemoveItem(1)), ActionOutcome::STATE);
        assert_eq!(t.view().compact, "All done");
        // Ids are never reused after removal.
        t.on_action(&WidgetAction::AddItem("next".into()));
        assert_eq!(t.state.items.last().unwrap().id, 2);
    }

    #[test]
    fn limits_and_state_repair() {
        let mut t = Todo::default();
        for i in 0..MAX_ITEMS + 5 {
            t.on_action(&WidgetAction::AddItem(format!("task {i}")));
        }
        assert_eq!(t.state.items.len(), MAX_ITEMS);
        assert!(matches!(t.view().body, WidgetBody::List(ListView { can_add: false, .. })));
        t.on_action(&WidgetAction::AddItem("x".repeat(500)));

        let mut r = Todo::default();
        r.restore_state(&serde_json::json!({
            "items": [
                {"id": 3, "text": " a ", "done": false},
                {"id": 3, "text": "dup", "done": false},
                {"id": -1, "text": "neg", "done": false},
                {"id": 4, "text": "   ", "done": true}
            ],
            "next_id": 0
        }))
        .unwrap();
        assert_eq!(items(&r), vec![(3, "a".into(), false)]);
        assert_eq!(r.state.next_id, 4, "next id moves past existing ids");
        assert!(r.restore_state(&serde_json::json!({"items": "nope"})).is_err());

        let roundtrip = t.state().unwrap();
        let mut back = Todo::default();
        back.restore_state(&roundtrip).unwrap();
        assert_eq!(back.state, t.state);
    }
}
