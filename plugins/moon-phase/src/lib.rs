//! Example plugin: moon phase from the mean synodic month.
//!
//! Uses the mean lunar cycle (29.530588853 days) from the new moon of
//! 2000-01-06 18:14 UTC. The true phase varies around the mean by up to
//! ~14 hours, which the card states rather than pretending to precision.

use novabar_plugin_sdk::{export_plugin, Body, Health, Item, Plugin, Update, Value, View};

const SYNODIC_DAYS: f64 = 29.530_588_853;
/// 2000-01-06T18:14:00Z in Unix milliseconds.
const REFERENCE_NEW_MOON_MS: f64 = 947_182_440_000.0;
const DAY_MS: f64 = 86_400_000.0;

/// Age of the moon in days (0 = new moon) at `now_ms`.
pub fn age_days(now_ms: i64) -> f64 {
    ((now_ms as f64 - REFERENCE_NEW_MOON_MS) / DAY_MS).rem_euclid(SYNODIC_DAYS)
}

/// Fraction of the disc that is lit, 0..=1.
pub fn illumination(age: f64) -> f64 {
    (1.0 - (2.0 * std::f64::consts::PI * age / SYNODIC_DAYS).cos()) / 2.0
}

pub fn phase_name(age: f64) -> &'static str {
    let eighth = SYNODIC_DAYS / 8.0;
    match ((age + eighth / 2.0) / eighth) as u32 % 8 {
        0 => "New moon",
        1 => "Waxing crescent",
        2 => "First quarter",
        3 => "Waxing gibbous",
        4 => "Full moon",
        5 => "Waning gibbous",
        6 => "Last quarter",
        _ => "Waning crescent",
    }
}

/// Days until the moon reaches `target_age` (0 = new, half cycle = full).
fn days_until(age: f64, target_age: f64) -> f64 {
    (target_age - age).rem_euclid(SYNODIC_DAYS)
}

fn format_days(d: f64) -> String {
    match d {
        d if d < 1.0 => "today".into(),
        d if d < 2.0 => "tomorrow".into(),
        d => format!("in {} days", d.round() as i64),
    }
}

pub struct Moon {
    south: bool,
    now_ms: Option<i64>,
}

impl Plugin for Moon {
    fn init(config: &Value, _state: Option<&Value>) -> Self {
        let mut m = Moon { south: false, now_ms: None };
        let _ = m.configure(config);
        m
    }

    fn configure(&mut self, config: &Value) -> Result<(), String> {
        self.south = config.get("hemisphere").and_then(Value::as_str) == Some("south");
        Ok(())
    }

    fn update(&mut self, ctx: &Update) {
        self.now_ms = Some(ctx.now_ms);
    }

    fn view(&self) -> View {
        let Some(now) = self.now_ms else {
            return View { compact: "…".into(), title: "Moon".into(), health: Health::Pending, ..Default::default() };
        };
        let age = age_days(now);
        let lit = illumination(age);
        let full = days_until(age, SYNODIC_DAYS / 2.0);
        let new = days_until(age, 0.0);
        View {
            compact: format!("{:.0}%", lit * 100.0),
            title: "Moon".into(),
            value: phase_name(age).into(),
            detail: format!("{:.0}% lit", lit * 100.0),
            progress: Some((age / SYNODIC_DAYS) as f32),
            health: Health::Normal,
            body: Body::List {
                items: vec![
                    Item { secondary: "Now".into(), text: phase_name(age).into() },
                    Item { secondary: "Full".into(), text: format_days(full) },
                    Item { secondary: "New".into(), text: format_days(new) },
                    Item {
                        secondary: "Sky".into(),
                        // Seen from the southern hemisphere the lit side is mirrored.
                        text: format!("lit on the {}", if (age < SYNODIC_DAYS / 2.0) != self.south { "right" } else { "left" }),
                    },
                ],
                placeholder: String::new(),
            },
        }
    }
}

export_plugin!(Moon);

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR_MS: i64 = 3_600_000;

    #[test]
    fn known_phases() {
        // Published new moon 2024-04-08 18:21 UTC (total eclipse) — mean model within 14 h.
        let new_moon = 1_712_600_460_000;
        let a = age_days(new_moon);
        assert!(!(0.6..=SYNODIC_DAYS - 0.6).contains(&a), "age {a}");
        assert!(illumination(a) < 0.01);
        // Published full moon 2024-04-23 23:49 UTC.
        let full = 1_713_916_140_000;
        assert!((age_days(full) - SYNODIC_DAYS / 2.0).abs() < 0.6);
        assert!(illumination(age_days(full)) > 0.99);
        assert_eq!(phase_name(age_days(full)), "Full moon");
        assert_eq!(phase_name(age_days(new_moon + 7 * 24 * HOUR_MS)), "First quarter");
    }

    #[test]
    fn view_counts_down() {
        let mut m = Moon::init(&novabar_plugin_sdk::json!({"hemisphere": "north"}), None);
        assert_eq!(m.view().health, Health::Pending);
        m.update(&Update { now_ms: 1_712_600_460_000, utc_offset_min: 0, system: None });
        let v = m.view();
        assert_eq!(v.value, "New moon");
        let Body::List { items, .. } = v.body else { panic!() };
        assert_eq!(items[0].text, "New moon");
        assert_eq!(items[1].secondary, "Full");
        assert_eq!(items[1].text, "in 15 days");
    }
}
