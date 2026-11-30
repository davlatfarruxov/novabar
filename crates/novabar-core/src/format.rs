//! Human-readable formatting helpers shared by widgets.

const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// Format a byte count with binary multiples, e.g. `15.8 GB`.
pub fn bytes(value: u64) -> String {
    let mut v = value as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value} B")
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[unit])
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

/// Format a throughput, e.g. `1.2 MB/s`.
pub fn rate(bytes_per_sec: f64) -> String {
    let b = if bytes_per_sec.is_finite() && bytes_per_sec > 0.0 { bytes_per_sec } else { 0.0 };
    format!("{}/s", bytes(b.round() as u64))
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
    fn formats_rates_and_percent() {
        assert_eq!(rate(-5.0), "0 B/s");
        assert_eq!(rate(f64::NAN), "0 B/s");
        assert_eq!(rate(2048.0), "2.0 KB/s");
        assert_eq!(percent(42.4), "42%");
        assert_eq!(percent(150.0), "100%");
    }
}
