//! Calendar Events: upcoming events from the user's primary Google Calendar
//! (read-only `calendar.events.readonly` scope).

use std::time::Duration;

use chrono::{DateTime, Datelike, Local, NaiveDate};
use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, ConfigError, ConfigField, ConfigFieldKind, DataRequest, DataResult, Health, ListItem, ListView,
    UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize,
    WidgetView,
};
use novabar_integrations::oauth::GOOGLE_CALENDAR;
use novabar_integrations::providers::google::{CalendarData, EventSummary};
use serde::{Deserialize, Serialize};

use crate::account::{clip, connect_view, google_fields, needs_connect, on_connect};
use crate::Remote;

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "internet.calendar_events",
    name: "Calendar Events",
    category: WidgetCategory::Internet,
    description: "Your next meetings and events from Google Calendar (read-only).",
    default_size: WidgetSize::Large,
    icon: "M4.5 6.5h15v13h-15z M4.5 10.5h15 M8.5 4v4 M15.5 4v4 M8 14h3",
};

pub const FACTORY: WidgetFactory = WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Events::default()) };

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EventsConfig {
    /// How many days ahead to look.
    pub days: u8,
    pub max: u8,
}

impl Default for EventsConfig {
    fn default() -> Self {
        Self { days: 7, max: 6 }
    }
}

#[derive(Debug)]
pub struct Events {
    config: EventsConfig,
    remote: Remote<CalendarData>,
    now: DateTime<Local>,
}

impl Default for Events {
    fn default() -> Self {
        Self { config: EventsConfig::default(), remote: Remote::default(), now: Local::now() }
    }
}

enum When {
    AllDay(NaiveDate),
    Timed(DateTime<Local>, DateTime<Local>),
}

fn when(e: &EventSummary) -> Option<When> {
    if e.all_day {
        Some(When::AllDay(NaiveDate::parse_from_str(&e.start, "%Y-%m-%d").ok()?))
    } else {
        let p = |s: &str| DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Local));
        Some(When::Timed(p(&e.start)?, p(&e.end)?))
    }
}

/// Short label for the event's time relative to `now`.
fn label(w: &When, now: DateTime<Local>) -> String {
    let today = now.date_naive();
    match w {
        When::AllDay(d) if *d <= today => "Today".into(),
        When::AllDay(d) if *d == today.succ_opt().unwrap_or(today) => "Tmrw".into(),
        When::AllDay(d) => novabar_core::format::weekday_short(d.weekday()).to_owned(),
        When::Timed(s, e) if *s <= now && now < *e => "Now".into(),
        When::Timed(s, _) if s.date_naive() == today => s.format("%H:%M").to_string(),
        When::Timed(s, _) => format!("{} {}", novabar_core::format::weekday_short(s.weekday()), s.format("%H:%M")),
    }
}

impl Widget for Events {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        // Time labels ("Now", "10:00") follow the clock between fetches.
        UpdateTrigger::Interval(Duration::from_secs(30))
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.now = ctx.now;
    }

    fn view(&self) -> WidgetView {
        if needs_connect(self.remote.error.as_ref()) {
            return connect_view("Events", "Google", self.remote.error.as_ref());
        }
        let Some(d) = &self.remote.data else { return self.remote.placeholder("Events", "Loading your calendar…") };
        let now = self.now;
        let parsed: Vec<(&EventSummary, When)> = d
            .events
            .iter()
            .filter_map(|e| when(e).map(|w| (e, w)))
            // Drop events that ended since the last fetch.
            .filter(|(_, w)| !matches!(w, When::Timed(_, end) if *end <= now))
            .collect();
        let today = now.date_naive();
        let current = parsed.iter().find(|(_, w)| matches!(w, When::Timed(s, e) if *s <= now && now < *e));
        let next_today = parsed.iter().find(|(_, w)| matches!(w, When::Timed(s, _) if *s > now && s.date_naive() == today));
        let (compact, health) = match (current, next_today) {
            (Some((e, _)), _) => (novabar_core::t!("Now · {}", clip(&e.title, 18)), Health::Warning),
            (None, Some((e, When::Timed(s, _)))) => {
                let mins = (*s - now).num_minutes();
                (format!("{} {}", s.format("%H:%M"), clip(&e.title, 16)), if mins <= 10 { Health::Warning } else { Health::Normal })
            }
            _ => ("Free".into(), Health::Normal),
        };
        let detail = match next_today {
            Some((_, When::Timed(s, _))) if current.is_none() => match (*s - now).num_minutes() {
                m if m < 60 => novabar_core::t!("next in {} min", m),
                m => novabar_core::t!("next in {} h {} min", m / 60, m % 60),
            },
            _ if current.is_some() => "in progress".into(),
            _ => "nothing else today".into(),
        };
        WidgetView {
            compact,
            title: "Events".into(),
            value: String::new(),
            detail: format!("{detail}{}", self.remote.stale_note()),
            health,
            body: WidgetBody::List(ListView {
                items: parsed
                    .iter()
                    .enumerate()
                    .map(|(i, (e, w))| ListItem {
                        id: i as i32,
                        text: match &e.location {
                            Some(l) => format!("{} · {}", e.title, l),
                            None => e.title.clone(),
                        },
                        done: false,
                        secondary: label(w, now),
                    })
                    .collect(),
                placeholder: novabar_core::t!("No events in the next {} days", self.config.days),
                can_add: false,
                readonly: true,
            }),
            ..Default::default()
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let c: EventsConfig = match config {
            serde_json::Value::Null => EventsConfig::default(),
            c => serde_json::from_value(c.clone())?,
        };
        if !(1..=14).contains(&c.days) || !(1..=10).contains(&c.max) {
            return Err(ConfigError::Invalid("days must be 1-14 and events 1-10".into()));
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("events config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        let mut f = vec![
            ConfigField { key: "days", label: "Days ahead", kind: ConfigFieldKind::Number { min: 1.0, max: 14.0, step: 1.0 } },
            ConfigField { key: "max", label: "Events shown", kind: ConfigFieldKind::Number { min: 1.0, max: 10.0, step: 1.0 } },
        ];
        f.extend(google_fields(GOOGLE_CALENDAR.account));
        f
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        on_connect(action, GOOGLE_CALENDAR.account).unwrap_or(ActionOutcome::NONE)
    }

    fn data_request(&self) -> Option<DataRequest> {
        Some(DataRequest {
            provider: "google_calendar",
            params: serde_json::json!({ "days": self.config.days, "max": self.config.max }),
            interval: Duration::from_secs(300),
            secret: Some(GOOGLE_CALENDAR.account),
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

    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 3, 2, h, m, 0).unwrap()
    }

    fn rfc(t: DateTime<Local>) -> String {
        t.to_rfc3339()
    }

    #[test]
    fn labels_next_and_now() {
        let mut w = Events::default();
        let snap = SystemSnapshot::default();
        w.update(&UpdateContext { now: at(9, 50), system: &snap });
        w.on_data(&Ok(serde_json::json!({"events": [
            {"title": "Standup", "start": rfc(at(10, 0)), "end": rfc(at(10, 15)), "all_day": false, "location": "Room 2"},
            {"title": "Offsite", "start": "2026-03-03", "end": "2026-03-04", "all_day": true, "location": null},
            {"title": "Review", "start": rfc(at(10, 0) + chrono::Duration::days(2)), "end": rfc(at(11, 0) + chrono::Duration::days(2)), "all_day": false, "location": null}
        ]})));
        let v = w.view();
        assert_eq!(v.compact, "10:00 Standup");
        assert_eq!(v.detail, "next in 10 min");
        assert_eq!(v.health, Health::Warning);
        let WidgetBody::List(l) = &v.body else { panic!() };
        let labels: Vec<_> = l.items.iter().map(|i| i.secondary.as_str()).collect();
        assert_eq!(labels, ["10:00", "Tmrw", "Wed 10:00"]);
        assert_eq!(l.items[0].text, "Standup · Room 2");

        w.update(&UpdateContext { now: at(10, 5), system: &snap });
        assert_eq!(w.view().compact, "Now · Standup");
        w.update(&UpdateContext { now: at(10, 20), system: &snap });
        let v = w.view();
        assert_eq!((v.compact.as_str(), v.detail.as_str()), ("Free", "nothing else today"));
        let WidgetBody::List(l) = &v.body else { panic!() };
        assert_eq!(l.items.len(), 2, "finished events drop out without a refetch");
    }

    #[test]
    fn config_bounds() {
        let mut w = Events::default();
        assert!(w.configure(&serde_json::json!({"days": 30})).is_err());
        w.configure(&serde_json::json!({"days": 3, "max": 4})).unwrap();
        assert_eq!(w.data_request().unwrap().params, serde_json::json!({"days": 3, "max": 4}));
    }
}
