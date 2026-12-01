//! Temperature sensor and disk selection (pure helpers + sysinfo glue).

use sysinfo::{Components, Disks};

/// Choose the CPU temperature from `(label, °C)` sensor readings.
///
/// Prefers package/die sensors (coretemp "Package id", k10temp "Tctl"/"Tdie",
/// "CPU"), then any core sensor; ignores implausible readings. ACPI thermal
/// zones are a last resort because they are often a motherboard sensor.
pub fn pick_cpu_temp(readings: &[(String, f32)]) -> Option<f32> {
    let plausible = |t: f32| t.is_finite() && (5.0..=125.0).contains(&t);
    let rank = |label: &str| -> Option<u8> {
        let l = label.to_ascii_lowercase();
        if l.contains("package") || l.contains("tctl") || l.contains("tdie") || l.contains("cpu") {
            Some(0)
        } else if l.contains("core") || l.contains("k10temp") || l.contains("coretemp") || l.contains("zenpower") {
            Some(1)
        } else if l.contains("acpitz") || l.contains("thermal zone") || l.contains("thermalzone") {
            Some(2)
        } else {
            None
        }
    };
    let best_rank = readings.iter().filter(|(_, t)| plausible(*t)).filter_map(|(l, _)| rank(l)).min()?;
    readings
        .iter()
        .filter(|(l, t)| plausible(*t) && rank(l) == Some(best_rank))
        .map(|(_, t)| *t)
        .reduce(f32::max)
}

pub fn cpu_temperature(components: &Components) -> Option<f32> {
    let readings: Vec<(String, f32)> = components
        .iter()
        .filter_map(|c| c.temperature().map(|t| (c.label().to_owned(), t)))
        .collect();
    pick_cpu_temp(&readings)
}

/// Mount point of the system volume: `%SystemDrive%\` on Windows, `/` elsewhere.
pub fn system_mount() -> String {
    #[cfg(windows)]
    {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        format!("{drive}\\")
    }
    #[cfg(not(windows))]
    {
        "/".to_owned()
    }
}

/// `(mount, used, total)` of the system volume, falling back to the largest disk.
pub fn system_disk(disks: &Disks) -> Option<(String, u64, u64)> {
    let want = system_mount().to_ascii_lowercase();
    let pick = disks
        .iter()
        .find(|d| d.mount_point().to_string_lossy().to_ascii_lowercase() == want)
        .or_else(|| disks.iter().filter(|d| !d.is_removable()).max_by_key(|d| d.total_space()))?;
    let total = pick.total_space();
    (total > 0).then(|| {
        (pick.mount_point().to_string_lossy().into_owned(), total.saturating_sub(pick.available_space()), total)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(l: &str, t: f32) -> (String, f32) {
        (l.to_owned(), t)
    }

    #[test]
    fn prefers_package_sensors() {
        let readings = [r("acpitz temp1", 30.0), r("coretemp Core 0", 51.0), r("coretemp Package id 0", 55.0)];
        assert_eq!(pick_cpu_temp(&readings), Some(55.0));
        assert_eq!(pick_cpu_temp(&[r("k10temp Tctl", 61.5), r("nvme Composite", 40.0)]), Some(61.5));
        assert_eq!(pick_cpu_temp(&[r("coretemp Core 0", 50.0), r("coretemp Core 1", 58.0)]), Some(58.0));
        assert_eq!(pick_cpu_temp(&[r("acpitz", 41.0)]), Some(41.0), "last resort");
        assert_eq!(pick_cpu_temp(&[r("nvme Composite", 40.0), r("amdgpu edge", 50.0)]), None, "not CPU sensors");
        assert_eq!(pick_cpu_temp(&[r("CPU", -273.0), r("CPU", 255.0)]), None, "implausible");
        assert_eq!(pick_cpu_temp(&[]), None);
    }
}
