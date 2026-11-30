//! System monitoring.
//!
//! A single [`Sampler`] refreshes only the subsystems NovaBar shows (CPU usage,
//! memory, network counters, power status) instead of a full `sysinfo`
//! refresh, and [`run`] publishes snapshots on a Tokio `watch` channel so any
//! number of consumers read the latest value without extra sampling.

mod power;

use std::sync::Arc;
use std::time::{Duration, Instant};

use novabar_core::{MemoryInfo, Metric, NetworkRate, SystemSnapshot};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, Networks, RefreshKind, System};
use tokio::sync::watch;

/// Default sampling period. CPU usage needs at least
/// `sysinfo::MINIMUM_CPU_UPDATE_INTERVAL` between refreshes.
pub const DEFAULT_INTERVAL: Duration = Duration::from_millis(1500);

pub struct Sampler {
    /// `None` when the platform refused to provide CPU/memory information.
    system: Option<System>,
    /// `None` when network counters are unavailable.
    networks: Option<Networks>,
    last_sample: Option<Instant>,
    sequence: u64,
    cpu_brand: String,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    pub fn new() -> Self {
        let system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::nothing().with_usage())
                .with_memory(MemoryRefreshKind::nothing().with_ram()),
        )
        .map_err(|e| tracing::warn!(error = %e, "CPU/memory information unavailable"))
        .ok();
        let networks = Networks::new_with_refreshed_list()
            .map_err(|e| tracing::warn!(error = %e, "network counters unavailable"))
            .ok();
        let cpu_brand = system
            .as_ref()
            .and_then(|s| s.cpus().first())
            .map(|c| c.brand().trim().to_owned())
            .unwrap_or_default();
        Self { system, networks, last_sample: None, sequence: 0, cpu_brand }
    }

    /// Take one sample. The first call reports CPU and network as `Pending`
    /// because both are deltas between two refreshes.
    pub fn sample(&mut self) -> SystemSnapshot {
        let now = Instant::now();
        let elapsed = self.last_sample.map(|t| now.duration_since(t));
        self.last_sample = Some(now);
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

        let network = match (self.networks.as_mut(), elapsed) {
            (None, _) => Metric::Unsupported,
            (Some(nets), elapsed) => {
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

        SystemSnapshot {
            sequence: self.sequence,
            cpu_percent,
            cpu_cores,
            cpu_brand: self.cpu_brand.clone(),
            memory,
            network,
            // No GPU backend yet (planned: PDH "GPU Engine" counters / NVML / ADLX).
            // Report it honestly as unsupported rather than 0%.
            gpu_percent: Metric::Unsupported,
            battery: power::battery(),
        }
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

/// Run the sampler forever, publishing on `tx`. Stops when every receiver is
/// dropped. Sampling runs on a blocking thread so a slow WMI/driver call can
/// never stall the async runtime.
pub async fn run(interval: Duration, tx: watch::Sender<Arc<SystemSnapshot>>) {
    let interval = interval.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    let mut sampler = Some(Sampler::new());
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        let mut s = sampler.take().expect("sampler present");
        let joined = tokio::task::spawn_blocking(move || {
            let snap = s.sample();
            (s, snap)
        })
        .await;
        let (s, snap) = match joined {
            Ok(v) => v,
            Err(e) => {
                tracing::error!(error = %e, "sampler task panicked; restarting sampler");
                (Sampler::new(), SystemSnapshot::default())
            }
        };
        sampler = Some(s);
        if tx.send(Arc::new(snap)).is_err() {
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
        assert!(first.memory.value().is_some(), "memory is available on any test host");
        assert_eq!(first.gpu_percent, Metric::Unsupported);
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let second = s.sample();
        assert_eq!(second.sequence, 2);
        let cpu = *second.cpu_percent.value().expect("cpu after second sample");
        assert!((0.0..=100.0).contains(&cpu));
        assert!(second.network.value().is_some());
        assert!(second.cpu_cores > 0);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn run_publishes_and_stops_when_receivers_drop() {
        let (tx, mut rx) = watch::channel(Arc::new(SystemSnapshot::default()));
        let handle = tokio::spawn(run(Duration::from_millis(250), tx));
        rx.changed().await.unwrap();
        assert_eq!(rx.borrow().sequence, 1);
        rx.changed().await.unwrap();
        assert_eq!(rx.borrow().sequence, 2);
        drop(rx);
        tokio::time::timeout(Duration::from_secs(5), handle).await.unwrap().unwrap();
    }
}
