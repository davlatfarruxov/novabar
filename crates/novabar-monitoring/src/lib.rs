//! System monitoring.
//!
//! A dedicated sampler thread owns every OS handle (sysinfo state, PDH query,
//! COM audio endpoint, WinRT media session) and publishes a [`SystemSnapshot`]
//! on a Tokio `watch` channel, so any number of consumers read the latest
//! value without extra sampling. Widgets never touch the OS: they return a
//! [`SystemCommand`], which [`Monitor::command`] executes on that thread.
//!
//! Only the subsystems NovaBar shows are refreshed, each at its own cadence
//! (CPU/memory/network/GPU/media every tick, temperatures every 4th, disk
//! space every 20th).

mod brightness;
mod gpu;
mod media_name;
mod platform;
mod power;
mod sensors;
mod wifi;
#[cfg(windows)]
mod win;

pub use gpu::{adapter_memory, aggregate_engines, luid_key};
pub use media_name::app_display_name;
pub use sensors::pick_cpu_temp;

use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use novabar_core::{
    DiskInfo, IoRate, MemoryInfo, Metric, NetworkRate, SystemCommand, SystemSnapshot,
};
use sysinfo::{Components, CpuRefreshKind, Disks, MemoryRefreshKind, Networks, RefreshKind, System};
use tokio::sync::watch;

/// Default sampling period. CPU usage needs at least
/// `sysinfo::MINIMUM_CPU_UPDATE_INTERVAL` between refreshes.
pub const DEFAULT_INTERVAL: Duration = Duration::from_millis(1500);
/// After a media/volume command, re-sample quickly so the UI reflects it.
const COMMAND_FEEDBACK_DELAY: Duration = Duration::from_millis(150);
const TEMPS_EVERY: u64 = 4;
const DISK_SPACE_EVERY: u64 = 20;

pub struct Sampler {
    system: Option<System>,
    networks: Option<Networks>,
    components: Option<Components>,
    disks: Option<Disks>,
    platform: platform::Platform,
    last_sample: Option<Instant>,
    sequence: u64,
    cpu_brand: String,
    /// Slow-cadence values carried between ticks.
    cpu_temp: Metric<f32>,
    disk: Metric<DiskInfo>,
    wifi: Metric<Option<novabar_core::WifiInfo>>,
    brightness: Metric<novabar_core::BrightnessInfo>,
    #[cfg(windows)]
    wlan: wifi::Wlan,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    /// Create on the thread that will call [`Sampler::sample`] (Windows COM).
    pub fn new() -> Self {
        let system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::nothing().with_usage())
                .with_memory(MemoryRefreshKind::nothing().with_ram()),
        )
        .map_err(|e| tracing::warn!(error = %e, "CPU/memory information unavailable"))
        .ok();
        let cpu_brand = system
            .as_ref()
            .and_then(|s| s.cpus().first())
            .map(|c| c.brand().trim().to_owned())
            .unwrap_or_default();
        Self {
            system,
            networks: Networks::new_with_refreshed_list()
                .map_err(|e| tracing::warn!(error = %e, "network counters unavailable"))
                .ok(),
            components: Components::new_with_refreshed_list().ok(),
            disks: Disks::new_with_refreshed_list().ok(),
            platform: platform::Platform::new(),
            last_sample: None,
            sequence: 0,
            cpu_brand,
            cpu_temp: Metric::Pending,
            disk: Metric::Pending,
            wifi: Metric::Pending,
            brightness: Metric::Pending,
            #[cfg(windows)]
            wlan: wifi::Wlan::open(),
        }
    }

    /// Take one sample. The first call reports delta-based metrics (CPU,
    /// network, disk I/O) as `Pending`.
    pub fn sample(&mut self) -> SystemSnapshot {
        let now = Instant::now();
        let elapsed = self.last_sample.map(|t| now.duration_since(t));
        self.last_sample = Some(now);
        let tick = self.sequence;
        self.sequence += 1;

        let (cpu_percent, cpu_cores, memory) = match self.system.as_mut() {
            Some(sys) => {
                sys.refresh_cpu_usage();
                sys.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
                let cpu = match elapsed {
                    Some(_) => Metric::Value(sys.global_cpu_usage().clamp(0.0, 100.0)),
                    None => Metric::Pending,
                };
                let total = sys.total_memory();
                let mem = if total == 0 {
                    Metric::Unsupported
                } else {
                    Metric::Value(MemoryInfo { used_bytes: sys.used_memory(), total_bytes: total })
                };
                (cpu, sys.cpus().len(), mem)
            }
            None => (Metric::Unsupported, 0, Metric::Unsupported),
        };

        let network = match self.networks.as_mut() {
            None => Metric::Unsupported,
            Some(nets) => {
                nets.refresh(true);
                match elapsed {
                    None => Metric::Pending,
                    Some(dt) => {
                        let (rx, tx) = nets.values().fold((0u64, 0u64), |(rx, tx), n| {
                            (rx.saturating_add(n.received()), tx.saturating_add(n.transmitted()))
                        });
                        Metric::Value(NetworkRate {
                            rx_bytes_per_sec: per_second(rx, dt),
                            tx_bytes_per_sec: per_second(tx, dt),
                        })
                    }
                }
            }
        };

        let disk_io = match self.disks.as_mut() {
            None => Metric::Unsupported,
            Some(disks) => {
                disks.refresh(true);
                if tick % DISK_SPACE_EVERY == 0 {
                    self.disk = match sensors::system_disk(disks) {
                        Some((mount, used, total)) => {
                            Metric::Value(DiskInfo { mount, used_bytes: used, total_bytes: total })
                        }
                        None => Metric::Unsupported,
                    };
                }
                match elapsed {
                    None => Metric::Pending,
                    Some(dt) => {
                        let (r, w) = disks.iter().fold((0u64, 0u64), |(r, w), d| {
                            let u = d.usage();
                            (r.saturating_add(u.read_bytes), w.saturating_add(u.written_bytes))
                        });
                        Metric::Value(IoRate { read_bytes_per_sec: per_second(r, dt), write_bytes_per_sec: per_second(w, dt) })
                    }
                }
            }
        };
        if self.disks.is_none() {
            self.disk = Metric::Unsupported;
        }

        if tick % TEMPS_EVERY == 0 {
            self.cpu_temp = match self.components.as_mut() {
                Some(c) => {
                    c.refresh(false);
                    sensors::cpu_temperature(c).map_or(Metric::Unsupported, Metric::Value)
                }
                None => Metric::Unsupported,
            };
        }

        if tick % TEMPS_EVERY == 0 {
            self.wifi = self.sample_wifi();
            // DDC/CI reads are slow (tens of ms); sample at the slow cadence.
            self.brightness = self.platform.brightness();
        }
        let gpu = self.platform.gpu();
        SystemSnapshot {
            sequence: self.sequence,
            cpu_percent,
            cpu_cores,
            cpu_brand: self.cpu_brand.clone(),
            cpu_temp_c: self.cpu_temp,
            memory,
            network,
            gpu_percent: gpu.usage,
            gpu_name: gpu.name,
            gpu_memory: gpu.memory,
            gpu_temp_c: gpu.temp_c,
            disk: self.disk.clone(),
            disk_io,
            battery: power::battery(),
            media: self.platform.media(),
            volume: self.platform.volume(),
            wifi: self.wifi.clone(),
            brightness: self.brightness,
        }
    }

    fn sample_wifi(&self) -> Metric<Option<novabar_core::WifiInfo>> {
        #[cfg(windows)]
        return self.wlan.sample();
        #[cfg(target_os = "linux")]
        return wifi::sample_linux(std::path::Path::new("/"));
        #[allow(unreachable_code)]
        Metric::Unsupported
    }

    /// Re-read only media and volume (cheap), for quick command feedback.
    fn refresh_controls(&mut self, snap: &mut SystemSnapshot) {
        snap.media = self.platform.media();
        snap.volume = self.platform.volume();
        self.brightness = self.platform.brightness();
        snap.brightness = self.brightness;
        self.sequence += 1;
        snap.sequence = self.sequence;
    }

    pub fn execute(&mut self, cmd: SystemCommand) -> Result<(), String> {
        self.platform.execute(cmd)
    }
}

/// Convert a byte delta over `dt` into bytes/second.
pub fn per_second(bytes: u64, dt: Duration) -> f64 {
    let secs = dt.as_secs_f64();
    if secs <= f64::EPSILON {
        0.0
    } else {
        bytes as f64 / secs
    }
}

enum Msg {
    Command(SystemCommand),
    Stop,
}

/// Handle to the sampler thread. Dropping it stops and joins the thread.
pub struct Monitor {
    snapshots: watch::Receiver<Arc<SystemSnapshot>>,
    tx: mpsc::Sender<Msg>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Monitor {
    pub fn spawn(interval: Duration) -> std::io::Result<Self> {
        let interval = interval.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let (snap_tx, snapshots) = watch::channel(Arc::new(SystemSnapshot::default()));
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("novabar-sampler".into())
            .spawn(move || sampler_thread(interval, snap_tx, rx))?;
        Ok(Self { snapshots, tx, thread: Some(thread) })
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<SystemSnapshot>> {
        self.snapshots.clone()
    }

    /// Execute a system command on the sampler thread (non-blocking).
    pub fn command(&self, cmd: SystemCommand) {
        let _ = self.tx.send(Msg::Command(cmd));
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn sampler_thread(
    interval: Duration,
    tx: watch::Sender<Arc<SystemSnapshot>>,
    rx: mpsc::Receiver<Msg>,
) {
    let mut sampler = Sampler::new();
    let mut last = sampler.sample();
    if tx.send(Arc::new(last.clone())).is_err() {
        return;
    }
    let mut next_full = Instant::now() + interval;
    let mut next_feedback: Option<Instant> = None;
    loop {
        let deadline = next_feedback.map_or(next_full, |f| f.min(next_full));
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Msg::Command(cmd)) => {
                if let Err(e) = sampler.execute(cmd) {
                    tracing::info!(?cmd, error = %e, "system command not executed");
                }
                next_feedback = Some(Instant::now() + COMMAND_FEEDBACK_DELAY);
                continue;
            }
            Ok(Msg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        if now >= next_full {
            last = sampler.sample();
            next_full = now + interval;
            next_feedback = None;
        } else if next_feedback.is_some_and(|f| now >= f) {
            sampler.refresh_controls(&mut last);
            next_feedback = None;
        } else {
            continue;
        }
        if tx.send(Arc::new(last.clone())).is_err() {
            tracing::debug!("all snapshot receivers dropped; stopping sampler");
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_second_math() {
        assert_eq!(per_second(1000, Duration::from_millis(500)), 2000.0);
        assert_eq!(per_second(1000, Duration::ZERO), 0.0);
    }

    #[test]
    fn first_sample_is_pending_then_values() {
        let mut s = Sampler::new();
        let first = s.sample();
        assert_eq!(first.cpu_percent, Metric::Pending);
        assert_eq!(first.network, Metric::Pending);
        assert_eq!(first.disk_io, Metric::Pending);
        assert!(first.memory.value().is_some(), "memory is available on any test host");
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let second = s.sample();
        assert_eq!(second.sequence, 2);
        let cpu = *second.cpu_percent.value().expect("cpu after second sample");
        assert!((0.0..=100.0).contains(&cpu));
        assert!(second.network.value().is_some());
        assert!(second.cpu_cores > 0);
        // Whatever this host supports, nothing is fabricated: values are
        // either real or explicitly Pending/Unsupported, never NaN.
        if let Metric::Value(t) = second.cpu_temp_c {
            assert!(t.is_finite());
        }
        if let Metric::Value(d) = &first.disk {
            assert!(d.total_bytes > 0 && d.used_bytes <= d.total_bytes);
        }
    }

    #[test]
    fn monitor_publishes_executes_and_stops() {
        let m = Monitor::spawn(Duration::from_millis(250)).unwrap();
        let mut rx = m.subscribe();
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        rt.block_on(async {
            rx.changed().await.unwrap();
            let a = rx.borrow_and_update().sequence;
            rx.changed().await.unwrap();
            assert!(rx.borrow().sequence > a);
        });
        // Commands on an unsupported platform are rejected, not fatal.
        m.command(SystemCommand::ToggleMute);
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), rx.changed()).await.unwrap().unwrap();
        });
        let start = Instant::now();
        drop(m);
        assert!(start.elapsed() < Duration::from_secs(3), "drop joins promptly");
    }
}
