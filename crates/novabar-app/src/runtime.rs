//! Background runtime: system sampling, widget scheduling, metric history.
//!
//! Runs a single-threaded Tokio runtime on its own OS thread so the UI thread
//! only ever receives small "these rows changed" messages.
// Visibility/edge/theme/autostart are driven by the Windows tray & hotkeys;
// the non-Windows dev preview has no shell, so those paths are unused there.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::{Arc, Mutex};
use std::time::Instant;

use chrono::Local;
use novabar_core::{
    HostUpdate, Metric, SystemSnapshot, UpdateContext, WidgetAction, WidgetHost,
    WidgetInstanceSpec, WidgetRegistry,
};
use novabar_storage::Storage;
use novabar_ui::{slint, DockWindow};
use tokio::sync::{mpsc, watch};

/// Retention for down-sampled metric history.
const HISTORY_RETENTION_SECS: i64 = 7 * 24 * 3600;

#[derive(Debug)]
pub enum Command {
    Activate(usize),
    /// While paused (dock hidden), widgets still update but nothing is pushed to the UI.
    SetPaused(bool),
    Shutdown,
}

pub struct RuntimeHandle {
    tx: mpsc::UnboundedSender<Command>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl RuntimeHandle {
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    pub fn shutdown(mut self) {
        let _ = self.tx.send(Command::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn spawn(
    registry: WidgetRegistry,
    specs: Vec<WidgetInstanceSpec>,
    storage: Arc<Mutex<Storage>>,
    ui: slint::Weak<DockWindow>,
) -> anyhow::Result<RuntimeHandle> {
    let (tx, rx) = mpsc::unbounded_channel();
    let thread = std::thread::Builder::new().name("novabar-runtime".into()).spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread().enable_time().build() {
            Ok(rt) => rt,
            Err(e) => {
                tracing::error!(error = %e, "failed to start async runtime");
                return;
            }
        };
        rt.block_on(run(registry, specs, storage, ui, rx));
        tracing::info!("runtime stopped");
    })?;
    Ok(RuntimeHandle { tx, thread: Some(thread) })
}

fn push(ui: &slint::Weak<DockWindow>, update: HostUpdate) {
    let ui = ui.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui.upgrade() {
            match update {
                HostUpdate::Layout(entries) => novabar_ui::set_layout(&ui, &entries),
                HostUpdate::Views(rows) => novabar_ui::update_rows(&ui, &rows),
            }
        }
    });
}

async fn run(
    registry: WidgetRegistry,
    specs: Vec<WidgetInstanceSpec>,
    storage: Arc<Mutex<Storage>>,
    ui: slint::Weak<DockWindow>,
    mut rx: mpsc::UnboundedReceiver<Command>,
) {
    let (snap_tx, mut snap_rx) = watch::channel(Arc::new(SystemSnapshot::default()));
    tokio::spawn(novabar_monitoring::run(novabar_monitoring::DEFAULT_INTERVAL, snap_tx));

    let mut host = WidgetHost::new();
    let mut snapshot = snap_rx.borrow().clone();
    {
        let ctx = UpdateContext { now: Local::now(), system: &snapshot };
        for (id, err) in host.load(&registry, &specs, &ctx, Instant::now()) {
            tracing::warn!(instance = %id, error = %err, "skipping widget");
        }
    }
    push(&ui, HostUpdate::Layout(host.layout()));

    let mut paused = false;
    let mut recorder = HistoryRecorder::default();

    loop {
        let deadline = host.next_deadline();
        let sleep = async {
            match deadline {
                Some(d) => tokio::time::sleep_until(tokio::time::Instant::from_std(d)).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            changed = snap_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                snapshot = snap_rx.borrow_and_update().clone();
                let ctx = UpdateContext { now: Local::now(), system: &snapshot };
                let rows = host.on_system_sample(&ctx);
                if !paused && !rows.is_empty() {
                    push(&ui, HostUpdate::Views(rows));
                }
                if let Some(batch) = recorder.observe(&snapshot) {
                    persist_history(storage.clone(), batch);
                }
            }
            _ = sleep => {
                let ctx = UpdateContext { now: Local::now(), system: &snapshot };
                let rows = host.tick(Instant::now(), &ctx);
                if !paused && !rows.is_empty() {
                    push(&ui, HostUpdate::Views(rows));
                }
            }
            cmd = rx.recv() => match cmd {
                Some(Command::Activate(row)) => {
                    if let Some(change) = host.action(row, &WidgetAction::Activate) {
                        push(&ui, HostUpdate::Views(vec![change]));
                        save_layout(storage.clone(), host.specs());
                    }
                }
                Some(Command::SetPaused(p)) => {
                    let resumed = paused && !p;
                    paused = p;
                    if resumed {
                        push(&ui, HostUpdate::Layout(host.layout()));
                    }
                }
                Some(Command::Shutdown) | None => break,
            }
        }
    }
}

fn save_layout(storage: Arc<Mutex<Storage>>, specs: Vec<WidgetInstanceSpec>) {
    tokio::task::spawn_blocking(move || {
        if let Ok(mut s) = storage.lock() {
            if let Err(e) = s.save_widgets(&specs) {
                tracing::warn!(error = %e, "failed to save widget layout");
            }
        }
    });
}

struct HistoryBatch {
    minute_ts: i64,
    samples: Vec<(&'static str, f64)>,
    prune_before: Option<i64>,
}

fn persist_history(storage: Arc<Mutex<Storage>>, batch: HistoryBatch) {
    tokio::task::spawn_blocking(move || {
        let Ok(mut s) = storage.lock() else { return };
        if let Err(e) = s.insert_samples(batch.minute_ts, &batch.samples) {
            tracing::warn!(error = %e, "failed to store metric history");
        }
        if let Some(before) = batch.prune_before {
            match s.prune_samples(before) {
                Ok(n) if n > 0 => tracing::debug!(rows = n, "pruned metric history"),
                Err(e) => tracing::warn!(error = %e, "failed to prune metric history"),
                _ => {}
            }
        }
    });
}

/// Averages samples per wall-clock minute; emits one row per metric per minute.
#[derive(Default)]
struct HistoryRecorder {
    minute: Option<i64>,
    cpu: (f64, u32),
    mem: (f64, u32),
    last_prune_hour: Option<i64>,
}

impl HistoryRecorder {
    fn observe(&mut self, snap: &SystemSnapshot) -> Option<HistoryBatch> {
        self.observe_at(Local::now().timestamp(), snap)
    }

    fn observe_at(&mut self, now: i64, snap: &SystemSnapshot) -> Option<HistoryBatch> {
        let minute = now - now.rem_euclid(60);
        let mut out = None;
        if let Some(prev) = self.minute.filter(|m| *m != minute) {
            let mut samples = Vec::new();
            if self.cpu.1 > 0 {
                samples.push(("cpu_percent", self.cpu.0 / self.cpu.1 as f64));
            }
            if self.mem.1 > 0 {
                samples.push(("memory_percent", self.mem.0 / self.mem.1 as f64));
            }
            let hour = now / 3600;
            let prune_before = (self.last_prune_hour != Some(hour)).then(|| {
                self.last_prune_hour = Some(hour);
                now - HISTORY_RETENTION_SECS
            });
            if !samples.is_empty() {
                out = Some(HistoryBatch { minute_ts: prev, samples, prune_before });
            }
            self.cpu = (0.0, 0);
            self.mem = (0.0, 0);
        }
        self.minute = Some(minute);
        if let Metric::Value(c) = snap.cpu_percent {
            self.cpu.0 += c as f64;
            self.cpu.1 += 1;
        }
        if let Metric::Value(m) = snap.memory {
            self.mem.0 += m.fraction() as f64 * 100.0;
            self.mem.1 += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use novabar_core::MemoryInfo;

    fn snap(cpu: Metric<f32>) -> SystemSnapshot {
        SystemSnapshot {
            cpu_percent: cpu,
            memory: Metric::Value(MemoryInfo { used_bytes: 1, total_bytes: 4 }),
            ..Default::default()
        }
    }

    #[test]
    fn recorder_averages_per_minute_and_skips_pending() {
        let mut r = HistoryRecorder::default();
        let t0 = 1_800_000_000; // divisible by 60 and 3600: a minute and hour boundary
        assert_eq!(t0 % 3600, 0);
        assert!(r.observe_at(t0 + 1, &snap(Metric::Value(10.0))).is_none());
        assert!(r.observe_at(t0 + 20, &snap(Metric::Value(30.0))).is_none());
        assert!(r.observe_at(t0 + 40, &snap(Metric::Pending)).is_none());
        let batch = r.observe_at(t0 + 61, &snap(Metric::Value(90.0))).expect("minute rolled over");
        assert_eq!(batch.minute_ts, t0);
        assert_eq!(batch.samples, vec![("cpu_percent", 20.0), ("memory_percent", 25.0)]);
        assert_eq!(batch.prune_before, Some(t0 + 61 - HISTORY_RETENTION_SECS));
        // Prune at most once per hour.
        let next = r.observe_at(t0 + 121, &snap(Metric::Value(90.0))).unwrap();
        assert_eq!(next.prune_before, None);
        assert_eq!(next.samples[0], ("cpu_percent", 90.0));
    }
}
