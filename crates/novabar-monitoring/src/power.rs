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

#[cfg(not(windows))]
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
}
