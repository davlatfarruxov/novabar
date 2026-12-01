//! Windows platform backend for the sampler thread.

mod audio;
mod brightness;
mod gpu;
mod media;

use novabar_core::{MediaInfo, MemoryInfo, Metric, SystemCommand, VolumeInfo};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::gpu::{adapter_memory, aggregate_engines, nvml::Nvml};
use crate::platform::GpuReading;

/// Balances `CoInitializeEx`. Declared as the *last* field of `Platform` so
/// it drops after every COM object (fields drop in declaration order).
struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balanced with the successful CoInitializeEx in `Platform::new`.
            unsafe { CoUninitialize() };
        }
    }
}

pub struct Platform {
    pdh: Option<gpu::PdhGpu>,
    adapter: Option<gpu::Adapter>,
    nvml: Option<Nvml>,
    audio: audio::Audio,
    media: media::Media,
    brightness: brightness::Brightness,
    _com: ComGuard,
}

impl Platform {
    /// Must be created on the thread that will use it (COM apartment).
    pub fn new() -> Self {
        // SAFETY: initialise COM (MTA) for this thread; balanced in Drop.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let adapter = gpu::primary_adapter();
        let pdh = gpu::PdhGpu::open();
        if pdh.is_none() {
            tracing::info!("GPU engine counters unavailable; GPU usage unsupported");
        }
        Self {
            pdh,
            adapter,
            nvml: Nvml::load(),
            audio: audio::Audio::new(),
            media: media::Media::new(),
            brightness: brightness::Brightness::new(),
            _com: ComGuard(com),
        }
    }

    pub fn gpu(&mut self) -> GpuReading {
        let luid = self.adapter.as_ref().map(|a| a.luid.clone());
        let sample = self.pdh.as_mut().and_then(|p| p.sample());
        let (usage, memory) = match sample {
            Some((engines, mem)) => {
                // Prefer the chosen adapter; if no instance matches its LUID,
                // fall back to all adapters rather than inventing a 0%.
                let usage = aggregate_engines(&engines, luid.as_deref())
                    .or_else(|| aggregate_engines(&engines, None))
                    .map_or(Metric::Pending, |v| Metric::Value(v as f32));
                let memory = match (&self.adapter, adapter_memory(&mem, luid.as_deref())) {
                    (Some(a), Some(used)) if a.dedicated_bytes > 0 => {
                        Metric::Value(MemoryInfo { used_bytes: used as u64, total_bytes: a.dedicated_bytes })
                    }
                    _ => Metric::Unsupported,
                };
                (usage, memory)
            }
            None if self.pdh.is_some() => (Metric::Pending, Metric::Pending),
            None => (Metric::Unsupported, Metric::Unsupported),
        };
        GpuReading {
            usage,
            name: self.adapter.as_ref().map(|a| a.name.clone()),
            memory,
            temp_c: self.nvml.as_ref().and_then(Nvml::temperature_c).map_or(Metric::Unsupported, Metric::Value),
        }
    }

    pub fn media(&mut self) -> Metric<Option<MediaInfo>> {
        self.media.sample()
    }

    pub fn volume(&mut self) -> Metric<VolumeInfo> {
        self.audio.volume()
    }

    pub fn brightness(&mut self) -> Metric<novabar_core::BrightnessInfo> {
        self.brightness.sample()
    }

    pub fn execute(&mut self, cmd: SystemCommand) -> Result<(), String> {
        match cmd {
            SystemCommand::MediaPlayPause | SystemCommand::MediaNext | SystemCommand::MediaPrevious => {
                self.media.execute(cmd)
            }
            SystemCommand::VolumeStep(d) => self.audio.step(d),
            SystemCommand::ToggleMute => self.audio.toggle_mute(),
            SystemCommand::BrightnessStep(d) => self.brightness.step(d),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every backend must initialise and answer without panicking, whatever
    /// the hardware (CI VMs and Wine have no GPU counters, panel or media).
    #[test]
    fn backends_initialise_and_answer() {
        let mut p = Platform::new();
        let gpu = p.gpu();
        let volume = p.volume();
        let media = p.media();
        let brightness = p.brightness();
        eprintln!("gpu name={:?} usage={:?} mem={:?}", gpu.name, gpu.usage, gpu.memory);
        eprintln!("volume={volume:?}");
        eprintln!("media={media:?}");
        eprintln!("brightness={brightness:?}");
        // Commands against missing devices fail with a message, never a panic.
        let r = p.execute(SystemCommand::BrightnessStep(5));
        eprintln!("brightness step: {r:?}");
        if !matches!(brightness, Metric::Value(_)) {
            assert!(r.is_err(), "no adjustable display means the step must report an error");
        }
        drop(p); // COM objects released before CoUninitialize
    }
}
