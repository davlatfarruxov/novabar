//! Master volume of the default playback device (Core Audio).

use novabar_core::{Metric, VolumeInfo};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

pub struct Audio {
    enumerator: Option<IMMDeviceEnumerator>,
}

impl Audio {
    /// Requires COM to be initialised on the calling thread.
    pub fn new() -> Self {
        // SAFETY: documented COM activation of the MMDevice enumerator.
        let enumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| tracing::info!(error = %e, "audio endpoint API unavailable"))
            .ok();
        Self { enumerator }
    }

    /// The *current* default device each time, so switching headphones/speakers
    /// is followed automatically.
    fn endpoint(&self) -> Option<IAudioEndpointVolume> {
        // SAFETY: COM calls on a live enumerator.
        unsafe {
            let device = self.enumerator.as_ref()?.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
        }
    }

    pub fn volume(&self) -> Metric<VolumeInfo> {
        if self.enumerator.is_none() {
            return Metric::Unsupported;
        }
        let Some(ep) = self.endpoint() else {
            // No playback device plugged in right now.
            return Metric::Unsupported;
        };
        // SAFETY: COM calls on a live endpoint.
        unsafe {
            match (ep.GetMasterVolumeLevelScalar(), ep.GetMute()) {
                (Ok(level), Ok(muted)) => Metric::Value(VolumeInfo { level: level.clamp(0.0, 1.0), muted: muted.as_bool() }),
                _ => Metric::Unsupported,
            }
        }
    }

    pub fn step(&self, delta: f32) -> Result<(), String> {
        let ep = self.endpoint().ok_or("no playback device")?;
        // SAFETY: COM calls on a live endpoint; null event-context GUID is allowed.
        unsafe {
            let level = ep.GetMasterVolumeLevelScalar().map_err(|e| e.to_string())?;
            let next = (level + delta).clamp(0.0, 1.0);
            ep.SetMasterVolumeLevelScalar(next, std::ptr::null()).map_err(|e| e.to_string())?;
            if delta > 0.0 && ep.GetMute().map(|m| m.as_bool()).unwrap_or(false) {
                ep.SetMute(false, std::ptr::null()).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn toggle_mute(&self) -> Result<(), String> {
        let ep = self.endpoint().ok_or("no playback device")?;
        // SAFETY: COM calls on a live endpoint.
        unsafe {
            let muted = ep.GetMute().map_err(|e| e.to_string())?.as_bool();
            ep.SetMute(!muted, std::ptr::null()).map_err(|e| e.to_string())
        }
    }
}
