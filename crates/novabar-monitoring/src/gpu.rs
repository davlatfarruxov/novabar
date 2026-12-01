//! GPU metrics helpers shared by the platform backends.
//!
//! * Windows: PDH "GPU Engine" counters (what Task Manager uses) + DXGI for the
//!   adapter name and dedicated memory; see `win::gpu`.
//! * Linux: amdgpu/i915 sysfs files.
//! * Temperature: NVIDIA NVML when the driver ships it. There is no
//!   vendor-neutral temperature API on Windows, so other GPUs report
//!   `Unsupported` rather than a made-up value.

use std::collections::HashMap;
use std::path::Path;

/// Task Manager semantics: per adapter (LUID) and engine type, sum the
/// utilisation of all processes; the GPU's usage is its busiest engine type.
///
/// `items` are `(instance name, value)` pairs from
/// `\GPU Engine(*)\Utilization Percentage`. When `luid` is given, only that
/// adapter counts. Returns `None` when no instance matched.
pub fn aggregate_engines(items: &[(String, f64)], luid: Option<&str>) -> Option<f64> {
    let mut sums: HashMap<(String, String), f64> = HashMap::new();
    for (name, value) in items {
        let lower = name.to_ascii_lowercase();
        let (Some(l), Some(engtype)) = (field(&lower, "luid_", 2), field(&lower, "engtype_", 1)) else {
            continue;
        };
        if luid.is_some_and(|want| !l.eq_ignore_ascii_case(want)) {
            continue;
        }
        if value.is_finite() && *value >= 0.0 {
            *sums.entry((l, engtype)).or_default() += value;
        }
    }
    sums.values().copied().reduce(f64::max).map(|v| v.min(100.0))
}

/// Extract `prefix` followed by `parts` underscore-separated tokens, e.g.
/// `field("…_luid_0x0_0xd1b8_phys_0…", "luid_", 2)` = `"0x0_0xd1b8"`.
fn field(name: &str, prefix: &str, parts: usize) -> Option<String> {
    let start = name.find(prefix)? + prefix.len();
    let tokens: Vec<&str> = name[start..].split('_').take(parts).collect();
    (tokens.len() == parts && tokens.iter().all(|t| !t.is_empty())).then(|| tokens.join("_"))
}

/// PDH instance-name form of an adapter LUID: `0xHHHHHHHH_0xLLLLLLLL`.
pub fn luid_key(high: i32, low: u32) -> String {
    format!("0x{:08x}_0x{:08x}", high as u32, low)
}

/// Sum of `\GPU Adapter Memory(*)\Dedicated Usage` for one adapter (bytes).
pub fn adapter_memory(items: &[(String, f64)], luid: Option<&str>) -> Option<f64> {
    let mut total = None;
    for (name, value) in items {
        let lower = name.to_ascii_lowercase();
        let Some(l) = field(&lower, "luid_", 2) else { continue };
        if luid.is_some_and(|want| !l.eq_ignore_ascii_case(want)) {
            continue;
        }
        if value.is_finite() && *value >= 0.0 {
            *total.get_or_insert(0.0) += value;
        }
    }
    total
}

// Linux-only backend; compiled everywhere so its tests run on any host.
/// Readings from Linux DRM sysfs (amdgpu exposes all of these; i915 none).
#[cfg_attr(windows, allow(dead_code))]
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SysfsGpu {
    pub busy_percent: Option<f32>,
    pub temp_c: Option<f32>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    pub vendor: Option<String>,
}

#[cfg_attr(windows, allow(dead_code))]
fn read_num<T: std::str::FromStr>(p: &Path) -> Option<T> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

/// Scan `<root>/class/drm/card*/device` for the first GPU reporting usage.
#[cfg_attr(windows, allow(dead_code))]
pub fn read_sysfs_gpu(root: &Path) -> Option<SysfsGpu> {
    let drm = root.join("class/drm");
    let mut cards: Vec<_> = std::fs::read_dir(&drm)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("card") && n[4..].chars().all(|c| c.is_ascii_digit()))
        .collect();
    cards.sort();
    for card in cards {
        let dev = drm.join(&card).join("device");
        let Some(busy) = read_num::<f32>(&dev.join("gpu_busy_percent")) else { continue };
        let temp_c = std::fs::read_dir(dev.join("hwmon")).ok().and_then(|mut it| {
            it.find_map(|e| e.ok().and_then(|e| read_num::<f32>(&e.path().join("temp1_input"))))
                .map(|milli| milli / 1000.0)
        });
        let vendor = std::fs::read_to_string(dev.join("vendor")).ok().map(|v| match v.trim() {
            "0x1002" => "AMD GPU".to_owned(),
            "0x8086" => "Intel GPU".to_owned(),
            "0x10de" => "NVIDIA GPU".to_owned(),
            other => format!("GPU {other}"),
        });
        return Some(SysfsGpu {
            busy_percent: Some(busy.clamp(0.0, 100.0)),
            temp_c,
            vram_used: read_num(&dev.join("mem_info_vram_used")),
            vram_total: read_num(&dev.join("mem_info_vram_total")),
            vendor,
        });
    }
    None
}

/// NVIDIA Management Library, loaded at runtime if the driver provides it.
pub mod nvml {
    use std::ffi::c_void;

    type InitFn = unsafe extern "C" fn() -> i32;
    type HandleFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
    type TempFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
    #[cfg_attr(windows, allow(dead_code))]
    type UtilFn = unsafe extern "C" fn(*mut c_void, *mut [u32; 2]) -> i32;
    type ShutdownFn = unsafe extern "C" fn() -> i32;

    const NVML_SUCCESS: i32 = 0;
    const NVML_TEMPERATURE_GPU: u32 = 0;

    pub struct Nvml {
        lib: libloading::Library,
        device: *mut c_void,
    }

    // SAFETY: NVML is thread-safe; the handle is only used from the sampler thread.
    unsafe impl Send for Nvml {}

    impl Nvml {
        /// Load NVML from its fixed system location (never the search path,
        /// to avoid DLL planting) and open GPU 0.
        pub fn load() -> Option<Self> {
            #[cfg(windows)]
            let path = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32").join("nvml.dll");
            #[cfg(not(windows))]
            let path = std::path::PathBuf::from("libnvidia-ml.so.1");
            // SAFETY: loading the vendor library; its initialisers are trusted driver code.
            let lib = unsafe { libloading::Library::new(&path) }.ok()?;
            // SAFETY: symbol signatures follow nvml.h.
            unsafe {
                let init: libloading::Symbol<InitFn> = lib.get(b"nvmlInit_v2\0").ok()?;
                if init() != NVML_SUCCESS {
                    return None;
                }
                let get: libloading::Symbol<HandleFn> = lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
                let mut device = std::ptr::null_mut();
                if get(0, &mut device) != NVML_SUCCESS || device.is_null() {
                    return None;
                }
                Some(Self { lib, device })
            }
        }

        pub fn temperature_c(&self) -> Option<f32> {
            // SAFETY: valid device handle from nvmlDeviceGetHandleByIndex_v2.
            unsafe {
                let f: libloading::Symbol<TempFn> = self.lib.get(b"nvmlDeviceGetTemperature\0").ok()?;
                let mut t = 0u32;
                (f(self.device, NVML_TEMPERATURE_GPU, &mut t) == NVML_SUCCESS).then_some(t as f32)
            }
        }

        #[cfg_attr(windows, allow(dead_code))]
        pub fn utilization_percent(&self) -> Option<f32> {
            // SAFETY: as above; nvmlUtilization_t is { gpu: u32, memory: u32 }.
            unsafe {
                let f: libloading::Symbol<UtilFn> = self.lib.get(b"nvmlDeviceGetUtilizationRates\0").ok()?;
                let mut u = [0u32; 2];
                (f(self.device, &mut u) == NVML_SUCCESS).then_some(u[0] as f32)
            }
        }
    }

    impl Drop for Nvml {
        fn drop(&mut self) {
            // SAFETY: balanced with the successful nvmlInit_v2 in `load`.
            unsafe {
                if let Ok(f) = self.lib.get::<ShutdownFn>(b"nvmlShutdown\0") {
                    f();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, v: f64) -> (String, f64) {
        (name.to_owned(), v)
    }

    #[test]
    fn aggregates_like_task_manager() {
        let a = "luid_0x00000000_0x0000D1B8";
        let b = "luid_0x00000000_0x0000E000";
        let items = vec![
            item(&format!("pid_10_{a}_phys_0_eng_0_engtype_3D"), 20.0),
            item(&format!("pid_11_{a}_phys_0_eng_0_engtype_3D"), 15.0),
            item(&format!("pid_10_{a}_phys_0_eng_3_engtype_VideoDecode"), 30.0),
            item(&format!("pid_12_{b}_phys_0_eng_0_engtype_3D"), 90.0),
            item("garbage", 50.0),
            item(&format!("pid_13_{a}_phys_0_eng_0_engtype_Copy"), f64::NAN),
        ];
        // Adapter A: 3D = 35, VideoDecode = 30 -> 35.
        assert_eq!(aggregate_engines(&items, Some("0x00000000_0x0000d1b8")), Some(35.0));
        // No filter: busiest engine overall (adapter B's 3D).
        assert_eq!(aggregate_engines(&items, None), Some(90.0));
        assert_eq!(aggregate_engines(&items, Some("0x1_0x2")), None);
        assert_eq!(aggregate_engines(&[item(&format!("pid_1_{a}_phys_0_eng_0_engtype_3D"), 250.0)], None), Some(100.0));
    }

    #[test]
    fn luid_and_memory() {
        assert_eq!(luid_key(0, 0xD1B8), "0x00000000_0x0000d1b8");
        assert_eq!(luid_key(-1, 1), "0xffffffff_0x00000001");
        let mem = vec![
            item("luid_0x00000000_0x0000D1B8_phys_0", 1024.0),
            item("luid_0x00000000_0x0000D1B8_phys_1", 1024.0),
            item("luid_0x00000000_0x0000E000_phys_0", 7.0),
        ];
        assert_eq!(adapter_memory(&mem, Some(&luid_key(0, 0xD1B8))), Some(2048.0));
        assert_eq!(adapter_memory(&mem, Some("0x9_0x9")), None);
    }

    #[test]
    fn reads_amdgpu_sysfs_fixture() {
        let root = std::env::temp_dir().join(format!("novabar-sysfs-{}", std::process::id()));
        let dev = root.join("class/drm/card0/device");
        std::fs::create_dir_all(dev.join("hwmon/hwmon3")).unwrap();
        std::fs::create_dir_all(root.join("class/drm/card0-DP-1")).unwrap();
        std::fs::write(dev.join("gpu_busy_percent"), "37\n").unwrap();
        std::fs::write(dev.join("hwmon/hwmon3/temp1_input"), "54000\n").unwrap();
        std::fs::write(dev.join("mem_info_vram_used"), "1073741824").unwrap();
        std::fs::write(dev.join("mem_info_vram_total"), "8589934592").unwrap();
        std::fs::write(dev.join("vendor"), "0x1002\n").unwrap();
        let g = read_sysfs_gpu(&root).unwrap();
        assert_eq!(g.busy_percent, Some(37.0));
        assert_eq!(g.temp_c, Some(54.0));
        assert_eq!(g.vram_total, Some(8 << 30));
        assert_eq!(g.vendor.as_deref(), Some("AMD GPU"));
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(read_sysfs_gpu(&root), None, "no drm dir -> unsupported");
    }
}
