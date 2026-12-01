//! Display brightness.
//!
//! * Windows: built-in panels through WMI (`root\WMI` `WmiMonitorBrightness`
//!   / `WmiMonitorBrightnessMethods.WmiSetBrightness`); otherwise the primary
//!   external monitor through DDC/CI (`dxva2` monitor configuration API).
//! * Linux: `/sys/class/backlight/*` (reading needs no privileges; writing
//!   needs a udev rule or group membership, reported as read-only otherwise).

#[cfg(target_os = "linux")]
pub use linux::Backlight;

/// Percentage from a raw backlight value (0..=max).
pub fn percent(raw: u64, max: u64) -> u8 {
    if max == 0 {
        0
    } else {
        ((raw.min(max) as f64 / max as f64) * 100.0).round() as u8
    }
}

/// Raw value for a target percentage, never 0 when the user asks for >0 %
/// (a raw 0 turns some panels fully off).
pub fn raw_for(percent: u8, max: u64) -> u64 {
    let p = percent.min(100) as u64;
    let raw = (p * max + 50) / 100;
    if p > 0 {
        raw.max(1)
    } else {
        0
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::path::{Path, PathBuf};

    use novabar_core::{BrightnessInfo, BrightnessSource, Metric};

    pub struct Backlight {
        dir: Option<PathBuf>,
    }

    impl Backlight {
        pub fn open(root: &Path) -> Self {
            let base = root.join("sys/class/backlight");
            let mut dirs: Vec<PathBuf> = std::fs::read_dir(&base)
                .map(|it| it.filter_map(Result::ok).map(|e| e.path()).collect())
                .unwrap_or_default();
            dirs.sort();
            Self { dir: dirs.into_iter().next() }
        }

        fn read(&self, name: &str) -> Option<u64> {
            std::fs::read_to_string(self.dir.as_ref()?.join(name)).ok()?.trim().parse().ok()
        }

        pub fn sample(&self) -> Metric<BrightnessInfo> {
            let (Some(cur), Some(max)) = (self.read("brightness"), self.read("max_brightness")) else {
                return Metric::Unsupported;
            };
            let writable = self
                .dir
                .as_ref()
                .is_some_and(|d| std::fs::OpenOptions::new().write(true).open(d.join("brightness")).is_ok());
            Metric::Value(BrightnessInfo { percent: super::percent(cur, max), source: BrightnessSource::Internal, writable })
        }

        pub fn step(&self, delta: i8) -> Result<(), String> {
            let dir = self.dir.as_ref().ok_or("no backlight")?;
            let (cur, max) = (self.read("brightness").ok_or("unreadable")?, self.read("max_brightness").ok_or("unreadable")?);
            let target = (super::percent(cur, max) as i16 + delta as i16).clamp(1, 100) as u8;
            std::fs::write(dir.join("brightness"), super::raw_for(target, max).to_string())
                .map_err(|e| format!("cannot change brightness ({e}); add a udev rule for the backlight device"))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn sysfs_fixture() {
            let root = std::env::temp_dir().join(format!("novabar-bl-{}", std::process::id()));
            let dev = root.join("sys/class/backlight/intel_backlight");
            std::fs::create_dir_all(&dev).unwrap();
            std::fs::write(dev.join("brightness"), "48000\n").unwrap();
            std::fs::write(dev.join("max_brightness"), "96000\n").unwrap();
            let b = Backlight::open(&root);
            assert_eq!(b.sample(), Metric::Value(BrightnessInfo { percent: 50, source: BrightnessSource::Internal, writable: true }));
            b.step(10).unwrap();
            assert_eq!(std::fs::read_to_string(dev.join("brightness")).unwrap(), "57600");
            b.step(-100).unwrap();
            assert_eq!(std::fs::read_to_string(dev.join("brightness")).unwrap(), "960", "never fully off");
            std::fs::remove_dir_all(&root).ok();
            assert_eq!(Backlight::open(&root).sample(), Metric::Unsupported);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions() {
        assert_eq!(percent(50, 100), 50);
        assert_eq!(percent(1, 0), 0);
        assert_eq!(percent(999, 100), 100);
        assert_eq!(raw_for(50, 255), 128);
        assert_eq!(raw_for(1, 10), 1, "small max still non-zero");
        assert_eq!(raw_for(0, 255), 0);
    }
}
