//! OS-specific sampling behind one interface. Everything here runs on the
//! dedicated sampler thread, which owns the long-lived OS handles.

use novabar_core::{MemoryInfo, Metric};

pub struct GpuReading {
    pub usage: Metric<f32>,
    pub name: Option<String>,
    pub memory: Metric<MemoryInfo>,
    pub temp_c: Metric<f32>,
}

#[cfg(windows)]
pub use crate::win::Platform;

#[cfg(not(windows))]
pub use portable::Platform;

#[cfg(not(windows))]
mod portable {
    use super::*;
    use crate::gpu::nvml::Nvml;
    use novabar_core::{MediaInfo, SystemCommand, VolumeInfo};

    /// Linux: amdgpu sysfs, then NVML. Media/volume need D-Bus MPRIS and
    /// PipeWire/PulseAudio backends, which are not implemented yet.
    pub struct Platform {
        nvml: Option<Nvml>,
        #[cfg(target_os = "linux")]
        backlight: crate::brightness::Backlight,
    }

    impl Platform {
        pub fn new() -> Self {
            Self {
                nvml: Nvml::load(),
                #[cfg(target_os = "linux")]
                backlight: crate::brightness::Backlight::open(std::path::Path::new("/")),
            }
        }

        pub fn gpu(&mut self) -> GpuReading {
            #[cfg(target_os = "linux")]
            if let Some(g) = crate::gpu::read_sysfs_gpu(std::path::Path::new("/sys")) {
                return GpuReading {
                    usage: g.busy_percent.map_or(Metric::Unsupported, Metric::Value),
                    name: g.vendor,
                    memory: match (g.vram_used, g.vram_total) {
                        (Some(u), Some(t)) if t > 0 => Metric::Value(MemoryInfo { used_bytes: u, total_bytes: t }),
                        _ => Metric::Unsupported,
                    },
                    temp_c: g.temp_c.map_or(Metric::Unsupported, Metric::Value),
                };
            }
            match &self.nvml {
                Some(n) => GpuReading {
                    usage: n.utilization_percent().map_or(Metric::Unsupported, Metric::Value),
                    name: Some("NVIDIA GPU".into()),
                    memory: Metric::Unsupported,
                    temp_c: n.temperature_c().map_or(Metric::Unsupported, Metric::Value),
                },
                None => GpuReading {
                    usage: Metric::Unsupported,
                    name: None,
                    memory: Metric::Unsupported,
                    temp_c: Metric::Unsupported,
                },
            }
        }

        pub fn media(&mut self) -> Metric<Option<MediaInfo>> {
            Metric::Unsupported
        }

        pub fn volume(&mut self) -> Metric<VolumeInfo> {
            Metric::Unsupported
        }

        pub fn brightness(&mut self) -> Metric<novabar_core::BrightnessInfo> {
            #[cfg(target_os = "linux")]
            return self.backlight.sample();
            #[allow(unreachable_code)]
            Metric::Unsupported
        }

        pub fn execute(&mut self, cmd: SystemCommand) -> Result<(), String> {
            match cmd {
                #[cfg(target_os = "linux")]
                SystemCommand::BrightnessStep(d) => self.backlight.step(d),
                _ => Err("media and volume control are not supported on this platform yet".into()),
            }
        }
    }
}
