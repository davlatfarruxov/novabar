//! Calendar widget: month grid with today highlighted and month navigation.
//!
//! Shows dates only. Calendar *events* need an account integration (Outlook /
//! Google), which is Phase 4; nothing is shown until then.

use std::time::Duration;

use chrono::{Datelike, Local, Months, NaiveDate, Weekday};
use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, CalendarDay, CalendarView, ConfigError, ConfigField, ConfigFieldKind, Health,
    UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody, WidgetCategory,
    WidgetDescriptor, WidgetSize, WidgetView,
};
use serde::{Deserialize, Serialize};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "productivity.calendar",
    name: "Calendar",
    category: WidgetCategory::Productivity,
    description: "Month at a glance with today highlighted. Click the title to jump back to today.",
    default_size: WidgetSize::Large,
    icon: "M4 6.5h16v13H4z M4 10h16 M8.5 4v4 M15.5 4v4 M8 13.5h1.5 M11.25 13.5h1.5 M14.5 13.5h1.5 M8 16.5h1.5 M11.25 16.5h1.5",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Calendar::default()) };

/// How far the user may page away from the current month.
const MAX_OFFSET: i32 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeekStart {
    #[default]
    Monday,
    Sunday,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CalendarConfig {
    pub week_start: WeekStart,
}

#[derive(Debug, Default)]
pub struct Calendar {
    config: CalendarConfig,
    today: Option<NaiveDate>,
    month_offset: i32,
}

impl Calendar {
    fn shown_month(&self, today: NaiveDate) -> NaiveDate {
        let first = today.with_day(1).expect("day 1 exists");
        let n = self.month_offset.unsigned_abs();
        if self.month_offset >= 0 {
            first.checked_add_months(Months::new(n)).unwrap_or(first)
        } else {
            first.checked_sub_months(Months::new(n)).unwrap_or(first)
        }
    }

    fn grid(&self, today: NaiveDate) -> CalendarView {
        let first = self.shown_month(today);
        let start_wd = match self.config.week_start {
            WeekStart::Monday => Weekday::Mon,
            WeekStart::Sunday => Weekday::Sun,
        };
        let lead = (7 + first.weekday().num_days_from_monday() - start_wd.num_days_from_monday()) % 7;
        let grid_start = first - chrono::Duration::days(lead as i64);
        let days = (0..42)
            .map(|i| {
                let d = grid_start + chrono::Duration::days(i);
                CalendarDay {
                    label: d.day().to_string(),
                    in_month: d.month() == first.month() && d.year() == first.year(),
                    today: d == today,
                }
            })
            .collect();
        let mut wd = start_wd;
        let weekdays = (0..7)
            .map(|_| {
                let label = novabar_core::i18n::tr_str(&wd.to_string()[..2]).to_owned();
                wd = wd.succ();
                label
            })
            .collect();
        CalendarView { title: format!("{} {}", novabar_core::format::month(first.month()), first.year()), weekdays, days }
    }
}

impl Widget for Calendar {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        // Only needs to notice midnight; the view is unchanged otherwise.
        UpdateTrigger::Interval(Duration::from_secs(30))
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.today = Some(ctx.now.date_naive());
    }

    fn view(&self) -> WidgetView {
        let today = self.today.unwrap_or_else(|| Local::now().date_naive());
        WidgetView {
            compact: format!("{} {}", novabar_core::format::weekday_short(today.weekday()), today.day()),
            title: "Calendar".into(),
            value: novabar_core::format::weekday(today.weekday()).to_owned(),
            detail: format!("{} {}", novabar_core::format::day_month(&today), today.year()),
            progress: None,
            health: if self.today.is_some() { Health::Normal } else { Health::Pending },
            history: Vec::new(),
            body: WidgetBody::Calendar(self.grid(today)),
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        self.config = serde_json::from_value(config.clone())?;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("calendar config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![ConfigField {
            key: "week_start",
            label: "Week starts on",
            kind: ConfigFieldKind::Choice(&[("monday", "Monday"), ("sunday", "Sunday")]),
        }]
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        match action {
            WidgetAction::Navigate(d) => {
                let next = (self.month_offset + d.signum()).clamp(-MAX_OFFSET, MAX_OFFSET);
                if next == self.month_offset {
                    return ActionOutcome::NONE;
                }
                self.month_offset = next;
                ActionOutcome::VIEW
            }
            WidgetAction::Activate if self.month_offset != 0 => {
                self.month_offset = 0;
                ActionOutcome::VIEW
            }
            _ => ActionOutcome::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use novabar_core::SystemSnapshot;

    fn cal_at(y: i32, m: u32, d: u32) -> Calendar {
        let mut c = Calendar::default();
        let snap = SystemSnapshot::default();
        let now = Local.with_ymd_and_hms(y, m, d, 12, 0, 0).single().unwrap();
        c.update(&UpdateContext { now, system: &snap });
        c
    }

    fn grid(c: &Calendar) -> CalendarView {
        match c.view().body {
            WidgetBody::Calendar(g) => g,
            other => panic!("expected calendar body, got {other:?}"),
        }
    }

    #[test]
    fn december_2026_monday_start() {
        let c = cal_at(2026, 12, 1); // a Tuesday
        let g = grid(&c);
        assert_eq!(g.title, "December 2026");
        assert_eq!(g.weekdays, ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]);
        assert_eq!(g.days.len(), 42);
        // Dec 1 2026 is a Tuesday: one leading day (Nov 30).
        assert_eq!((g.days[0].label.as_str(), g.days[0].in_month), ("30", false));
        assert_eq!((g.days[1].label.as_str(), g.days[1].in_month, g.days[1].today), ("1", true, true));
        assert_eq!(g.days.iter().filter(|d| d.in_month).count(), 31);
        assert_eq!(g.days.iter().filter(|d| d.today).count(), 1);
        assert_eq!(c.view().compact, "Tue 1");
    }

    #[test]
    fn sunday_start_and_navigation() {
        let mut c = cal_at(2026, 12, 1);
        c.configure(&serde_json::json!({"week_start": "sunday"})).unwrap();
        let g = grid(&c);
        assert_eq!(g.weekdays[0], "Su");
        assert_eq!(g.days[2].label, "1", "Sun 29, Mon 30, Tue 1");

        assert_eq!(c.on_action(&WidgetAction::Navigate(1)), ActionOutcome::VIEW);
        let g = grid(&c);
        assert_eq!(g.title, "January 2027");
        assert!(g.days.iter().all(|d| !d.today), "today is not in January");
        c.on_action(&WidgetAction::Navigate(-1));
        c.on_action(&WidgetAction::Navigate(-1));
        assert_eq!(grid(&c).title, "November 2026");
        assert_eq!(c.on_action(&WidgetAction::Activate), ActionOutcome::VIEW);
        assert_eq!(grid(&c).title, "December 2026");
        assert_eq!(c.on_action(&WidgetAction::Activate), ActionOutcome::NONE);
    }

    #[test]
    fn navigation_is_bounded_and_handles_month_ends() {
        let mut c = cal_at(2027, 1, 31);
        c.on_action(&WidgetAction::Navigate(1));
        assert_eq!(grid(&c).title, "February 2027", "Jan 31 + 1 month must not skip February");
        for _ in 0..500 {
            c.on_action(&WidgetAction::Navigate(1));
        }
        assert_eq!(c.month_offset, MAX_OFFSET);
    }

    #[test]
    fn rejects_bad_config() {
        let mut c = Calendar::default();
        assert!(c.configure(&serde_json::json!({"week_start": "friday"})).is_err());
    }
}
