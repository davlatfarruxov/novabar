//! Human-readable formatting helpers shared by widgets (in the interface language).

use crate::i18n::tr;

const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// Format a byte count with binary multiples, e.g. `15.8 GB`.
pub fn bytes(value: u64) -> String {
    let mut v = value as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    let name = tr(UNITS[unit]);
    if unit == 0 {
        format!("{value} {name}")
    } else if v >= 100.0 {
        format!("{v:.0} {name}")
    } else {
        format!("{v:.1} {name}")
    }
}

/// Format a throughput, e.g. `1.2 MB/s`.
pub fn rate(bytes_per_sec: f64) -> String {
    let b = if bytes_per_sec.is_finite() && bytes_per_sec > 0.0 { bytes_per_sec } else { 0.0 };
    crate::t!("{}/s", bytes(b.round() as u64))
}

/// Compact count, e.g. `950`, `4.2K`, `5.6M`, `1.1B`.
pub fn count(n: u64) -> String {
    let f = n as f64;
    if n < 1_000 {
        n.to_string()
    } else if n < 1_000_000 {
        format!("{:.1}K", f / 1e3)
    } else if n < 1_000_000_000 {
        format!("{:.1}M", f / 1e6)
    } else {
        format!("{:.1}B", f / 1e9)
    }
}

/// Dollar amount: `$0.42`, `$412.80`, `$12.3K`.
pub fn usd(v: f64) -> String {
    let v = if v.is_finite() { v.max(0.0) } else { 0.0 };
    if v >= 10_000.0 {
        format!("${:.1}K", v / 1e3)
    } else {
        format!("${v:.2}")
    }
}

/// Coarse relative time: "just now", "5m ago", "3h ago", "2d ago".
pub fn ago(secs: i64) -> String {
    match secs.max(0) {
        0..=59 => tr("just now").into(),
        s @ 60..=3599 => crate::t!("{}m ago", s / 60),
        s @ 3600..=86_399 => crate::t!("{}h ago", s / 3600),
        s => crate::t!("{}d ago", s / 86_400),
    }
}

const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const WEEKDAYS_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];
/// Month names as used after a day number ("1 December"); Russian declines them.
const MONTHS_OF: [&str; 12] = [
    "of January", "of February", "of March", "of April", "of May", "of June", "of July", "of August", "of September",
    "of October", "of November", "of December",
];

/// "Tuesday", in the interface language.
pub fn weekday(d: chrono::Weekday) -> &'static str {
    tr(WEEKDAYS[d.num_days_from_monday() as usize])
}

/// "Tue", in the interface language.
pub fn weekday_short(d: chrono::Weekday) -> &'static str {
    tr(WEEKDAYS_SHORT[d.num_days_from_monday() as usize])
}

/// "December" (standalone, e.g. a calendar title).
pub fn month(m: u32) -> &'static str {
    tr(MONTHS[(m.clamp(1, 12) - 1) as usize])
}

/// "1 December" (the English key "of December" yields "December").
pub fn day_month(d: &impl chrono::Datelike) -> String {
    let i = (d.month().clamp(1, 12) - 1) as usize;
    let of_month = match tr(MONTHS_OF[i]) {
        s if s == MONTHS_OF[i] => MONTHS[i],
        s => s,
    };
    crate::t!("{} {}", d.day(), of_month)
}

/// "Tuesday, 1 December".
pub fn long_date(d: impl chrono::Datelike) -> String {
    crate::t!("{}, {}", weekday(d.weekday()), day_month(&d))
}

/// Format a percentage without decimals, e.g. `42%`.
pub fn percent(value: f32) -> String {
    let v = if value.is_finite() { value.clamp(0.0, 100.0) } else { 0.0 };
    format!("{:.0}%", v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(16 * 1024 * 1024 * 1024), "16.0 GB");
        assert_eq!(bytes(512 * 1024 * 1024), "512 MB");
    }

    #[test]
    fn formats_counts_money_and_age() {
        assert_eq!(count(950), "950");
        assert_eq!(count(5_590_800), "5.6M");
        assert_eq!(usd(412.8), "$412.80");
        assert_eq!(usd(12_345.0), "$12.3K");
        assert_eq!(usd(f64::NAN), "$0.00");
        assert_eq!(ago(30), "just now");
        assert_eq!(ago(300), "5m ago");
        assert_eq!(ago(7200), "2h ago");
        assert_eq!(ago(200_000), "2d ago");
    }

    #[test]
    fn formats_rates_and_percent() {
        assert_eq!(rate(-5.0), "0 B/s");
        assert_eq!(rate(f64::NAN), "0 B/s");
        assert_eq!(rate(2048.0), "2.0 KB/s");
        assert_eq!(percent(42.4), "42%");
        assert_eq!(percent(150.0), "100%");
    }
}
