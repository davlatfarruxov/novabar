//! Wall-clock timer engines shared by Stopwatch, Countdown and Pomodoro.
//!
//! Running timers store an absolute end/start time (epoch ms), not a ticking
//! counter, so they stay correct across sleep, missed ticks and restarts.

use serde::{Deserialize, Serialize};

/// Milliseconds since the Unix epoch. Injected so tests control time.
pub type Clock = fn() -> i64;

pub fn system_clock() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// `MM:SS`, or `H:MM:SS` from one hour. Rounds up so a countdown shows
/// 00:01 until it truly ends.
pub fn hms(ms: i64, round_up: bool) -> String {
    let ms = ms.max(0);
    let secs = if round_up { (ms + 999) / 1000 } else { ms / 1000 };
    let (h, m, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Countdown {
    pub duration_ms: i64,
    /// Remaining while paused.
    pub remaining_ms: i64,
    /// Absolute end while running.
    pub end_at: Option<i64>,
}

impl Countdown {
    pub fn new(duration_ms: i64) -> Self {
        let d = duration_ms.max(0);
        Self { duration_ms: d, remaining_ms: d, end_at: None }
    }

    pub fn running(&self) -> bool {
        self.end_at.is_some()
    }

    pub fn remaining(&self, now: i64) -> i64 {
        match self.end_at {
            Some(end) => (end - now).max(0),
            None => self.remaining_ms.max(0),
        }
    }

    pub fn start(&mut self, now: i64) {
        if self.end_at.is_none() && self.remaining_ms > 0 {
            self.end_at = Some(now + self.remaining_ms);
        }
    }

    pub fn pause(&mut self, now: i64) {
        if let Some(end) = self.end_at.take() {
            self.remaining_ms = (end - now).max(0);
        }
    }

    pub fn toggle(&mut self, now: i64) {
        if self.running() {
            self.pause(now)
        } else {
            self.start(now)
        }
    }

    pub fn add(&mut self, ms: i64, max_ms: i64) {
        match &mut self.end_at {
            Some(end) => *end += ms,
            None => self.remaining_ms = (self.remaining_ms + ms).min(max_ms),
        }
        self.duration_ms = (self.duration_ms + ms).min(max_ms);
    }

    /// Fraction elapsed, 0..=1.
    pub fn progress(&self, now: i64) -> f32 {
        if self.duration_ms <= 0 {
            return 0.0;
        }
        (1.0 - self.remaining(now) as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
    }

    /// Running and reached zero: stop (remaining 0) and report `true` once.
    pub fn finish_if_due(&mut self, now: i64) -> bool {
        match self.end_at {
            Some(end) if now >= end => {
                self.end_at = None;
                self.remaining_ms = 0;
                true
            }
            _ => false,
        }
    }

    /// Sanity-check restored state (untrusted JSON from disk).
    pub fn sanitized(mut self, max_ms: i64) -> Self {
        self.duration_ms = self.duration_ms.clamp(0, max_ms);
        self.remaining_ms = self.remaining_ms.clamp(0, max_ms);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stopwatch {
    pub accumulated_ms: i64,
    pub started_at: Option<i64>,
}

impl Stopwatch {
    pub fn elapsed(&self, now: i64) -> i64 {
        self.accumulated_ms.max(0) + self.started_at.map_or(0, |s| (now - s).max(0))
    }

    pub fn running(&self) -> bool {
        self.started_at.is_some()
    }

    pub fn toggle(&mut self, now: i64) {
        match self.started_at.take() {
            Some(s) => self.accumulated_ms += (now - s).max(0),
            None => self.started_at = Some(now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting() {
        assert_eq!(hms(0, true), "00:00");
        assert_eq!(hms(1, true), "00:01");
        assert_eq!(hms(1999, false), "00:01");
        assert_eq!(hms(25 * 60_000, true), "25:00");
        assert_eq!(hms(3_725_000, false), "1:02:05");
        assert_eq!(hms(-5, true), "00:00");
    }

    #[test]
    fn countdown_lifecycle() {
        let mut c = Countdown::new(10_000);
        assert_eq!(c.remaining(0), 10_000);
        c.start(1_000);
        assert_eq!(c.remaining(4_000), 7_000);
        c.pause(4_000);
        assert_eq!(c.remaining(99_999), 7_000, "paused time does not run");
        c.start(100_000);
        assert!(!c.finish_if_due(106_999));
        assert!(c.finish_if_due(107_000));
        assert!(!c.finish_if_due(108_000), "reported once");
        assert_eq!(c.remaining(200_000), 0);
        assert_eq!(c.progress(200_000), 1.0);
        c.start(0);
        assert!(!c.running(), "a finished timer does not restart without reset");
    }

    #[test]
    fn countdown_add_and_sanitize() {
        let mut c = Countdown::new(60_000);
        c.add(60_000, 90_000);
        assert_eq!(c.remaining(0), 90_000);
        let wild = Countdown { duration_ms: i64::MAX, remaining_ms: -5, end_at: None }.sanitized(1000);
        assert_eq!((wild.duration_ms, wild.remaining_ms), (1000, 0));
    }

    #[test]
    fn stopwatch() {
        let mut s = Stopwatch::default();
        s.toggle(1_000);
        assert_eq!(s.elapsed(3_500), 2_500);
        s.toggle(3_500);
        assert_eq!(s.elapsed(99_000), 2_500);
        s.toggle(10_000);
        assert_eq!(s.elapsed(11_000), 3_500);
    }
}
