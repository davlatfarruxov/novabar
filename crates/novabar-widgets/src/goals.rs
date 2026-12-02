//! Daily Goals: a short checklist that resets every day and tracks a streak
//! of days on which every goal was completed.

use std::time::Duration;

use chrono::NaiveDate;
use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, ConfigError, Health, ListItem, ListView, UpdateContext, UpdateTrigger, Widget,
    WidgetAction, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
use serde::{Deserialize, Serialize};

use crate::timers::day_key;

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "productivity.goals",
    name: "Daily Goals",
    category: WidgetCategory::Productivity,
    description: "Up to 10 goals that reset each morning, with a streak for days you finish them all.",
    default_size: WidgetSize::Large,
    icon: "M12 21a9 9 0 1 0 0-18a9 9 0 1 0 0 18 M12 16.5a4.5 4.5 0 1 0 0-9a4.5 4.5 0 1 0 0 9 M12 12.01v-.02",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Goals::default()) };

pub const MAX_GOALS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Goal {
    id: i32,
    text: String,
    done: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct GoalsState {
    goals: Vec<Goal>,
    next_id: i32,
    /// Day the `done` flags belong to (YYYY-MM-DD).
    day: String,
    /// Consecutive completed days before `day`.
    streak: u32,
    best: u32,
}

#[derive(Debug, Default)]
pub struct Goals {
    state: GoalsState,
    dirty: bool,
}

impl Goals {
    fn all_done(&self) -> bool {
        !self.state.goals.is_empty() && self.state.goals.iter().all(|g| g.done)
    }

    /// Streak including today when today is already complete.
    fn current_streak(&self) -> u32 {
        self.state.streak + self.all_done() as u32
    }

    /// Roll the day over: score the finished day, clear the checkmarks.
    fn roll_to(&mut self, today: &str) {
        if self.state.day == today {
            return;
        }
        let previous = NaiveDate::parse_from_str(&self.state.day, "%Y-%m-%d").ok();
        let today_d = NaiveDate::parse_from_str(today, "%Y-%m-%d").ok();
        let consecutive = matches!((previous, today_d), (Some(p), Some(t)) if t.signed_duration_since(p).num_days() == 1);
        self.state.streak = if self.all_done() && consecutive { self.state.streak + 1 } else { 0 };
        self.state.best = self.state.best.max(self.state.streak);
        for g in &mut self.state.goals {
            g.done = false;
        }
        self.state.day = today.to_owned();
        self.dirty = true;
    }
}

fn clean(text: &str) -> Option<String> {
    let t: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
    (!t.is_empty()).then_some(t)
}

impl Widget for Goals {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }
    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(30))
    }
    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.roll_to(&day_key(ctx.now));
    }
    fn view(&self) -> WidgetView {
        let total = self.state.goals.len();
        let done = self.state.goals.iter().filter(|g| g.done).count();
        let streak = self.current_streak();
        let mut detail = novabar_core::t!("{}/{} today", done, total);
        if streak > 0 {
            detail.push_str(&novabar_core::tn!(" · {}-day streak", " · {}-day streak", streak));
        }
        WidgetView {
            compact: if total == 0 { novabar_core::t!("Goals").into() } else { novabar_core::t!("{}/{} goals", done, total) },
            title: "Daily goals".into(),
            value: String::new(),
            detail,
            progress: (total > 0).then(|| done as f32 / total as f32),
            health: Health::Normal,
            history: Vec::new(),
            body: WidgetBody::List(ListView {
                items: self.state.goals.iter().map(|g| ListItem { id: g.id, text: g.text.clone(), done: g.done, secondary: String::new() }).collect(),
                placeholder: if total >= MAX_GOALS { "Up to 10 goals".into() } else { "Add a daily goal…".into() },
                can_add: total < MAX_GOALS,
                readonly: false,
            }),
        }
    }
    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        match config {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Object(m) if m.is_empty() => Ok(()),
            _ => Err(ConfigError::Invalid("daily goals take no options".into())),
        }
    }
    fn config(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
    fn state(&self) -> Option<serde_json::Value> {
        serde_json::to_value(&self.state).ok()
    }
    fn restore_state(&mut self, state: &serde_json::Value) -> Result<(), ConfigError> {
        let mut s: GoalsState = serde_json::from_value(state.clone())?;
        let mut seen = std::collections::HashSet::new();
        s.goals.retain_mut(|g| match clean(&g.text) {
            Some(t) if g.id >= 0 && seen.insert(g.id) => {
                g.text = t;
                true
            }
            _ => false,
        });
        s.goals.truncate(MAX_GOALS);
        s.next_id = s.next_id.max(s.goals.iter().map(|g| g.id).max().unwrap_or(-1) + 1);
        self.state = s;
        Ok(())
    }
    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        match action {
            WidgetAction::AddItem(t) => {
                let Some(text) = clean(t) else { return ActionOutcome::NONE };
                if self.state.goals.len() >= MAX_GOALS || self.state.next_id == i32::MAX {
                    return ActionOutcome::NONE;
                }
                let id = self.state.next_id;
                self.state.next_id += 1;
                self.state.goals.push(Goal { id, text, done: false });
            }
            WidgetAction::ToggleItem(id) => match self.state.goals.iter_mut().find(|g| g.id == *id) {
                Some(g) => g.done = !g.done,
                None => return ActionOutcome::NONE,
            },
            WidgetAction::RemoveItem(id) => {
                let n = self.state.goals.len();
                self.state.goals.retain(|g| g.id != *id);
                if n == self.state.goals.len() {
                    return ActionOutcome::NONE;
                }
            }
            _ => return ActionOutcome::NONE,
        }
        ActionOutcome::STATE
    }
    fn take_state_changed(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goals_with(n: usize) -> Goals {
        let mut g = Goals::default();
        for i in 0..n {
            g.on_action(&WidgetAction::AddItem(format!("goal {i}")));
        }
        g
    }

    fn complete_all(g: &mut Goals) {
        for id in 0..g.state.goals.len() as i32 {
            if !g.state.goals[id as usize].done {
                g.on_action(&WidgetAction::ToggleItem(id));
            }
        }
    }

    #[test]
    fn streak_counts_consecutive_complete_days() {
        let mut g = goals_with(2);
        g.roll_to("2026-12-01");
        complete_all(&mut g);
        assert_eq!(g.view().detail, "2/2 today · 1-day streak");
        g.roll_to("2026-12-02");
        assert!(g.take_state_changed());
        assert_eq!(g.view().detail, "0/2 today · 1-day streak", "checkmarks reset, streak kept");
        complete_all(&mut g);
        g.roll_to("2026-12-03");
        assert_eq!(g.state.streak, 2);
        // Missed day 3 → streak resets.
        g.roll_to("2026-12-04");
        assert_eq!(g.state.streak, 0);
        assert_eq!(g.state.best, 2);
        // A gap of several days also resets even if the last day was complete.
        complete_all(&mut g);
        g.roll_to("2026-12-09");
        assert_eq!(g.state.streak, 0);
    }

    #[test]
    fn limits_and_restore() {
        let g = goals_with(12);
        assert_eq!(g.state.goals.len(), MAX_GOALS);
        assert!(matches!(g.view().body, WidgetBody::List(ListView { can_add: false, .. })));
        let mut r = Goals::default();
        r.restore_state(&serde_json::json!({"goals":[{"id":1,"text":"  read  ","done":true},{"id":1,"text":"dup","done":false}],"next_id":0,"day":"2026-12-01","streak":3,"best":5}))
            .unwrap();
        assert_eq!(r.state.goals.len(), 1);
        assert_eq!(r.state.goals[0].text, "read");
        assert_eq!(r.state.next_id, 2);
        assert!(r.restore_state(&serde_json::json!({"goals": 5})).is_err());
    }
}
