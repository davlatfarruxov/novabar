//! System metric data model.
//!
//! [`Metric`] makes the difference between "this value is zero",
//! "we have not sampled yet" and "this hardware/driver does not expose it"
//! explicit, so the UI never shows a fabricated `0%`.

use std::collections::VecDeque;

/// A sampled value that may be unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Metric<T> {
    /// No sample has been taken yet (e.g. CPU usage needs two samples).
    #[default]
    Pending,
    /// The platform, hardware or driver does not expose this metric.
    Unsupported,
    Value(T),
}

impl<T> Metric<T> {
    pub fn as_ref(&self) -> Metric<&T> {
        match self {
            Metric::Pending => Metric::Pending,
            Metric::Unsupported => Metric::Unsupported,
            Metric::Value(v) => Metric::Value(v),
        }
    }

    pub fn value(&self) -> Option<&T> {
        match self {
            Metric::Value(v) => Some(v),
            _ => None,
        }
    }

    pub fn is_supported(&self) -> bool {
        !matches!(self, Metric::Unsupported)
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Metric<U> {
        match self {
            Metric::Pending => Metric::Pending,
            Metric::Unsupported => Metric::Unsupported,
            Metric::Value(v) => Metric::Value(f(v)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MemoryInfo {
    pub used_bytes: u64,
    pub total_bytes: u64,
}

impl MemoryInfo {
    /// Fraction in 0..=1. Returns 0 when total is unknown (0).
    pub fn fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        }
    }
}

/// Network throughput in bytes per second, summed across interfaces.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NetworkRate {
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatteryInfo {
    /// 0..=100, when known.
    pub percent: Option<u8>,
    pub on_ac_power: Option<bool>,
    pub charging: bool,
}

/// Disk space of the system volume.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiskInfo {
    pub mount: String,
    pub used_bytes: u64,
    pub total_bytes: u64,
}

impl DiskInfo {
    pub fn fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        }
    }
}

/// Disk throughput summed over all physical disks.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct IoRate {
    pub read_bytes_per_sec: f64,
    pub write_bytes_per_sec: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackState {
    Playing,
    Paused,
    Stopped,
    #[default]
    Other,
}

/// The OS's current media session (Windows: GlobalSystemMediaTransportControls).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// App that owns the session, e.g. "Spotify".
    pub source: String,
    pub state: PlaybackState,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

/// The connected wireless network.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WifiInfo {
    /// Network name; `None` where the OS does not expose it to apps.
    pub ssid: Option<String>,
    /// 0..=100 signal quality.
    pub signal: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrightnessSource {
    /// Built-in laptop/tablet panel.
    #[default]
    Internal,
    /// External monitor over DDC/CI.
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BrightnessInfo {
    /// 0..=100.
    pub percent: u8,
    pub source: BrightnessSource,
    /// False when the level can be read but not changed (e.g. Linux without a udev rule).
    pub writable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VolumeInfo {
    /// 0..=1 scalar, as shown by the Windows volume flyout.
    pub level: f32,
    pub muted: bool,
}

/// One coherent sample of the machine's state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SystemSnapshot {
    /// Monotonic sequence number; increments with each published sample.
    pub sequence: u64,
    /// Global CPU usage in percent (0..=100).
    pub cpu_percent: Metric<f32>,
    pub cpu_cores: usize,
    pub cpu_brand: String,
    /// Hottest CPU package/core sensor in °C.
    pub cpu_temp_c: Metric<f32>,
    pub memory: Metric<MemoryInfo>,
    pub network: Metric<NetworkRate>,
    /// Busiest GPU engine in percent (Task Manager semantics).
    pub gpu_percent: Metric<f32>,
    pub gpu_name: Option<String>,
    /// Dedicated video memory in use / installed.
    pub gpu_memory: Metric<MemoryInfo>,
    pub gpu_temp_c: Metric<f32>,
    pub disk: Metric<DiskInfo>,
    pub disk_io: Metric<IoRate>,
    pub battery: Metric<BatteryInfo>,
    /// `Value(None)` = media is supported but nothing is playing.
    pub media: Metric<Option<MediaInfo>>,
    pub volume: Metric<VolumeInfo>,
    /// `Value(None)` = a Wi-Fi adapter exists but is not connected.
    pub wifi: Metric<Option<WifiInfo>>,
    pub brightness: Metric<BrightnessInfo>,
}

/// A request from a widget to change the system (executed by the
/// monitoring service, which owns the OS handles).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SystemCommand {
    MediaPlayPause,
    MediaNext,
    MediaPrevious,
    /// Change the master volume by this delta (clamped to 0..=1).
    VolumeStep(f32),
    /// Change display brightness by this many percentage points.
    BrightnessStep(i8),
    ToggleMute,
}

/// Fixed-capacity history of normalised (0..=1) values for sparklines.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    capacity: usize,
    values: VecDeque<f32>,
}

impl History {
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "history capacity must be > 0");
        Self { capacity, values: VecDeque::with_capacity(capacity) }
    }

    pub fn push(&mut self, value: f32) {
        let v = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        if self.values.len() == self.capacity {
            self.values.pop_front();
        }
        self.values.push_back(v);
    }

    pub fn to_vec(&self) -> Vec<f32> {
        self.values.iter().copied().collect()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metric_distinguishes_states() {
        let zero: Metric<f32> = Metric::Value(0.0);
        assert!(zero.is_supported());
        assert_eq!(zero.value(), Some(&0.0));
        assert!(!Metric::<f32>::Unsupported.is_supported());
        assert_eq!(Metric::<f32>::Pending.value(), None);
        assert_eq!(Metric::Value(2).map(|v| v * 2), Metric::Value(4));
        assert_eq!(Metric::<i32>::Unsupported.map(|v| v * 2), Metric::Unsupported);
    }

    #[test]
    fn history_is_bounded_and_clamped() {
        let mut h = History::new(3);
        for v in [0.1, 0.2, 0.3, 2.0, f32::NAN] {
            h.push(v);
        }
        assert_eq!(h.to_vec(), vec![0.3, 1.0, 0.0]);
        assert_eq!(h.len(), 3);
    }

    #[test]
    fn memory_fraction_handles_zero_total() {
        assert_eq!(MemoryInfo::default().fraction(), 0.0);
        let m = MemoryInfo { used_bytes: 4, total_bytes: 16 };
        assert!((m.fraction() - 0.25).abs() < f32::EPSILON);
    }
}
