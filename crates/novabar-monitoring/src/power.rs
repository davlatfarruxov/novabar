//! Battery / AC power status.

use novabar_core::{BatteryInfo, Metric};

#[cfg(windows)]
pub fn battery() -> Metric<BatteryInfo> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid, writable SYSTEM_POWER_STATUS.
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return Metric::Unsupported;
    }
    from_raw(status.ACLineStatus, status.BatteryFlag, status.BatteryLifePercent)
}

#[cfg(target_os = "linux")]
pub fn battery() -> Metric<BatteryInfo> {
    from_sysfs(std::path::Path::new("/sys"))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn battery() -> Metric<BatteryInfo> {
    Metric::Unsupported
}

/// Decode the documented `SYSTEM_POWER_STATUS` fields.
#[cfg_attr(not(windows), allow(dead_code))]
fn from_raw(ac_line: u8, flag: u8, percent: u8) -> Metric<BatteryInfo> {
    const NO_SYSTEM_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    const CHARGING: u8 = 8;
    if flag == UNKNOWN && percent == UNKNOWN {
        return Metric::Unsupported;
    }
    if flag & NO_SYSTEM_BATTERY != 0 {
        return Metric::Unsupported;
    }
    Metric::Value(BatteryInfo {
        percent: (percent <= 100).then_some(percent),
        on_ac_power: match ac_line {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        },
        charging: flag != UNKNOWN && flag & CHARGING != 0,
    })
}

/// Read `<root>/class/power_supply/*` (Linux power-supply class ABI).
#[cfg_attr(windows, allow(dead_code))]
fn from_sysfs(root: &std::path::Path) -> Metric<BatteryInfo> {
    let dir = root.join("class/power_supply");
    let Ok(entries) = std::fs::read_dir(&dir) else { return Metric::Unsupported };
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).ok().map(|s| s.trim().to_owned());
    let mut battery: Option<(Option<u8>, String)> = None;
    let mut on_ac = None;
    for e in entries.filter_map(Result::ok) {
        let p = e.path();
        match read(p.join("type")).as_deref() {
            Some("Battery") if battery.is_none() => {
                let pct = read(p.join("capacity")).and_then(|c| c.parse::<u8>().ok()).filter(|c| *c <= 100);
                battery = Some((pct, read(p.join("status")).unwrap_or_default()));
            }
            Some("Mains") => on_ac = read(p.join("online")).map(|o| o == "1").or(on_ac),
            _ => {}
        }
    }
    match battery {
        None => Metric::Unsupported,
        Some((percent, status)) => Metric::Value(BatteryInfo {
            percent,
            on_ac_power: on_ac.or(match status.as_str() {
                "Discharging" => Some(false),
                "Charging" | "Full" => Some(true),
                _ => None,
            }),
            charging: status == "Charging",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_power_status() {
        assert_eq!(from_raw(1, 128, 255), Metric::Unsupported, "desktop without battery");
        assert_eq!(from_raw(255, 255, 255), Metric::Unsupported);
        assert_eq!(
            from_raw(1, 8, 57),
            Metric::Value(BatteryInfo { percent: Some(57), on_ac_power: Some(true), charging: true })
        );
        assert_eq!(
            from_raw(0, 1, 90),
            Metric::Value(BatteryInfo { percent: Some(90), on_ac_power: Some(false), charging: false })
        );
    }

    #[test]
    fn reads_linux_power_supply_fixture() {
        let root = std::env::temp_dir().join(format!("novabar-ps-{}", std::process::id()));
        let ps = root.join("class/power_supply");
        std::fs::create_dir_all(ps.join("BAT0")).unwrap();
        std::fs::create_dir_all(ps.join("AC")).unwrap();
        std::fs::write(ps.join("BAT0/type"), "Battery\n").unwrap();
        std::fs::write(ps.join("BAT0/capacity"), "64\n").unwrap();
        std::fs::write(ps.join("BAT0/status"), "Charging\n").unwrap();
        std::fs::write(ps.join("AC/type"), "Mains\n").unwrap();
        std::fs::write(ps.join("AC/online"), "1\n").unwrap();
        assert_eq!(
            from_sysfs(&root),
            Metric::Value(BatteryInfo { percent: Some(64), on_ac_power: Some(true), charging: true })
        );
        std::fs::remove_dir_all(ps.join("BAT0")).unwrap();
        assert_eq!(from_sysfs(&root), Metric::Unsupported, "mains only -> no battery");
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(from_sysfs(&root), Metric::Unsupported);
    }
}
