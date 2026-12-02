//! Background runtime: system sampling, widget scheduling and editing,
//! persistence, metric history and gallery previews.
//!
//! Runs a single-threaded Tokio runtime on its own OS thread so the UI thread
//! only ever receives small "these rows changed" messages.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Local;
use novabar_core::host::InstanceInfo;
use novabar_core::{
    HostUpdate, Metric, SystemSnapshot, UpdateContext, WidgetAction, WidgetHost,
    WidgetInstanceSpec, WidgetRegistry, WidgetSize, WidgetView,
};
use novabar_storage::Storage;
use novabar_ui::{slint, DockWindow};
use tokio::sync::mpsc;

use crate::controller;

/// Retention for down-sampled metric history.
const HISTORY_RETENTION_SECS: i64 = 7 * 24 * 3600;
/// Typing in a note is saved this long after the last keystroke.
const STATE_SAVE_DEBOUNCE: Duration = Duration::from_millis(700);
/// How often gallery previews refresh while the gallery is open.
const PREVIEW_REFRESH: Duration = Duration::from_secs(3);

#[derive(Debug)]
pub enum Command {
    /// Interaction with the widget at a visible dock row.
    Action { row: usize, action: WidgetAction },
    Add(String),
    Remove(String),
    /// Move by `delta` positions among all instances (gallery arrows).
    Shift { id: String, delta: i32 },
    /// Drag-and-drop in the dock, by visible rows.
    MoveVisible { from: usize, to: usize },
    SetSize { id: String, size: WidgetSize },
    SetVisible { id: String, visible: bool },
    Configure { id: String, key: String, value: serde_json::Value },
    /// The gallery opened/closed: while open it receives instances and previews.
    GalleryOpen(bool),
    /// While paused (dock hidden), widgets still update but nothing is pushed to the UI.
    SetPaused(bool),
    /// A credential was saved or removed: refetch the integrations using it.
    SecretChanged(String),
    /// The interface language changed: re-render every widget.
    RefreshViews,
    /// Connect or disconnect an OAuth account (gallery button).
    Account(novabar_core::AccountAction),
    /// Check the update feed now (tray menu; Windows only).
    #[cfg_attr(not(windows), allow(dead_code))]
    CheckUpdatesNow,
    Shutdown,
}

/// Data for the widget gallery window.
pub struct GalleryData {
    pub instances: Vec<InstanceInfo>,
    /// `None` = keep the previous previews.
    pub previews: Option<Vec<(&'static str, WidgetView)>>,
    pub error: Option<String>,
    pub can_add: bool,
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
    registry: Arc<WidgetRegistry>,
    specs: Vec<WidgetInstanceSpec>,
    storage: Arc<Mutex<Storage>>,
    ui: slint::Weak<DockWindow>,
    updates: Option<(novabar_update::UpdateConfig, std::path::PathBuf)>,
) -> anyhow::Result<RuntimeHandle> {
    let (tx, rx) = mpsc::unbounded_channel();
    let thread = std::thread::Builder::new().name("novabar-runtime".into()).spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                tracing::error!(error = %e, "failed to start async runtime");
                return;
            }
        };
        rt.block_on(run(registry, specs, storage, ui, rx, updates));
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

fn push_gallery(data: GalleryData) {
    let _ = slint::invoke_from_event_loop(move || {
        controller::with_controller(move |c| c.on_gallery_data(data));
    });
}

/// Persistence jobs run strictly in order on one task, so a new widget's row
/// is always written before its state (foreign key) and saves never race.
enum PersistJob {
    Layout(Vec<WidgetInstanceSpec>),
    State(String, serde_json::Value),
    History(HistoryBatch),
}

async fn persistence_task(storage: Arc<Mutex<Storage>>, mut rx: mpsc::UnboundedReceiver<PersistJob>) {
    while let Some(job) = rx.recv().await {
        let storage = storage.clone();
        let _ = tokio::task::spawn_blocking(move || run_job(&storage, job)).await;
    }
}

fn run_job(storage: &Mutex<Storage>, job: PersistJob) {
    let Ok(mut s) = storage.lock() else { return };
    match job {
        PersistJob::Layout(specs) => {
            if let Err(e) = s.save_widgets(&specs) {
                tracing::warn!(error = %e, "failed to save widget layout");
            }
        }
        PersistJob::State(id, state) => {
            if let Err(e) = s.save_widget_state(&id, &state) {
                tracing::warn!(instance = %id, error = %e, "failed to save widget state");
            }
        }
        PersistJob::History(batch) => {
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
        }
    }
}

struct Runtime {
    monitor: novabar_monitoring::Monitor,
    scheduler: crate::integrations::Scheduler,
    registry: Arc<WidgetRegistry>,
    host: WidgetHost,
    snapshot: Arc<SystemSnapshot>,
    ui: slint::Weak<DockWindow>,
    persist: mpsc::UnboundedSender<PersistJob>,
    paused: bool,
    gallery_open: bool,
    pending_state: HashMap<String, serde_json::Value>,
    state_deadline: Option<Instant>,
    preview_deadline: Option<Instant>,
    /// Account sign-ins/outs report the credential they changed here.
    accounts_done: mpsc::UnboundedSender<String>,
}

impl Runtime {
    fn ctx_now(&self) -> (chrono::DateTime<Local>, Arc<SystemSnapshot>) {
        (Local::now(), self.snapshot.clone())
    }

    /// Forward widget alerts to the UI and persist self-changed state.
    fn after_updates(&mut self) {
        for n in self.host.drain_notifications() {
            tracing::info!(title = %n.title, "widget notification");
            let _ = slint::invoke_from_event_loop(move || {
                controller::with_controller(move |c| c.notify(&n.title, &n.body));
            });
        }
        for (id, state) in self.host.take_changed_states() {
            self.queue_state(id, state);
        }
    }

    fn push_views(&self, rows: Vec<(usize, WidgetView)>) {
        if !self.paused && !rows.is_empty() {
            push(&self.ui, HostUpdate::Views(rows));
        }
    }

    fn gallery_data(&self, with_previews: bool, error: Option<String>) -> GalleryData {
        let previews = with_previews.then(|| {
            let snap = self.snapshot.clone();
            let ctx = UpdateContext { now: Local::now(), system: &snap };
            self.registry
                .catalog()
                .into_iter()
                .filter_map(|d| WidgetHost::preview(&self.registry, d.kind, &ctx).map(|v| (d.kind, v)))
                .collect()
        });
        GalleryData {
            instances: self.host.instances(),
            previews,
            error,
            can_add: self.host.total() < novabar_core::host::MAX_INSTANCES,
        }
    }

    /// After add/remove/move/resize/visibility/config: refresh the dock,
    /// persist the layout and update the gallery.
    fn sync_integrations(&mut self) {
        self.scheduler.sync(self.host.data_requests(), Instant::now());
    }

    fn structure_changed(&mut self, error: Option<String>) {
        self.sync_integrations();
        push(&self.ui, HostUpdate::Layout(self.host.layout()));
        let _ = self.persist.send(PersistJob::Layout(self.host.specs()));
        if self.gallery_open {
            push_gallery(self.gallery_data(false, error));
        }
    }

    fn report(&self, error: String) {
        tracing::warn!(%error, "widget edit rejected");
        if self.gallery_open {
            push_gallery(self.gallery_data(false, Some(error)));
        }
    }

    fn queue_state(&mut self, id: String, state: serde_json::Value) {
        self.pending_state.insert(id, state);
        self.state_deadline.get_or_insert_with(|| Instant::now() + STATE_SAVE_DEBOUNCE);
    }

    fn flush_state(&mut self) {
        self.state_deadline = None;
        for (id, state) in self.pending_state.drain() {
            let _ = self.persist.send(PersistJob::State(id, state));
        }
    }

    fn handle(&mut self, cmd: Command) {
        let (now, snap) = self.ctx_now();
        let ctx = UpdateContext { now, system: &snap };
        match cmd {
            Command::Action { row, action } => {
                let result = self.host.action(row, &action);
                if let Some(change) = result.view {
                    self.push_views(vec![change]);
                }
                if result.config_changed {
                    self.sync_integrations();
                    let _ = self.persist.send(PersistJob::Layout(self.host.specs()));
                    if self.gallery_open {
                        push_gallery(self.gallery_data(false, None));
                    }
                }
                if let Some((id, state)) = result.state {
                    self.queue_state(id, state);
                }
                self.after_updates();
                if let Some(cmd) = result.command {
                    tracing::debug!(?cmd, "system command from widget");
                    self.monitor.command(cmd);
                }
                if let Some(account) = result.account {
                    tokio::spawn(crate::accounts::run(account, self.accounts_done.clone()));
                }
                // An action may change what a widget wants fetched (e.g. a
                // Spotify "next" command rides on its data request).
                self.sync_integrations();
            }
            Command::Add(kind) => match self.host.add(&self.registry, &kind, &ctx, Instant::now()) {
                Ok(id) => {
                    tracing::info!(instance = %id, "widget added");
                    self.structure_changed(None);
                }
                Err(e) => self.report(e.to_string()),
            },
            Command::Remove(id) => match self.host.remove(&id) {
                Ok(()) => {
                    self.pending_state.remove(&id);
                    tracing::info!(instance = %id, "widget removed");
                    self.structure_changed(None);
                }
                Err(e) => self.report(e.to_string()),
            },
            Command::Shift { id, delta } => {
                let Some(pos) = self.host.instances().iter().position(|i| i.instance_id == id) else {
                    return self.report(format!("no widget instance `{id}`"));
                };
                let to = (pos as i64 + delta as i64).clamp(0, self.host.total() as i64 - 1) as usize;
                if to != pos && self.host.move_to(&id, to).is_ok() {
                    self.structure_changed(None);
                }
            }
            Command::MoveVisible { from, to } => {
                if self.host.move_visible(from, to) {
                    self.structure_changed(None);
                }
            }
            Command::SetSize { id, size } => match self.host.set_size(&id, size) {
                Ok(true) => self.structure_changed(None),
                Ok(false) => {}
                Err(e) => self.report(e.to_string()),
            },
            Command::SetVisible { id, visible } => match self.host.set_visible(&id, visible) {
                Ok(true) => self.structure_changed(None),
                Ok(false) => {}
                Err(e) => self.report(e.to_string()),
            },
            Command::Configure { id, key, value } => {
                match self.host.configure_field(&id, &key, value, &ctx) {
                    Ok(()) => self.structure_changed(None),
                    Err(e) => self.report(e.to_string()),
                }
            }
            Command::GalleryOpen(open) => {
                self.gallery_open = open;
                if open {
                    push_gallery(self.gallery_data(true, None));
                    self.preview_deadline = Some(Instant::now() + PREVIEW_REFRESH);
                } else {
                    self.preview_deadline = None;
                }
            }
            Command::SecretChanged(name) => self.scheduler.secret_changed(&name, Instant::now()),
            Command::RefreshViews => {
                self.host.refresh_all_views();
                // Requests that depend on the language (weather place names) refetch.
                self.sync_integrations();
                push(&self.ui, HostUpdate::Layout(self.host.layout()));
                if self.gallery_open {
                    push_gallery(self.gallery_data(true, None));
                }
            }
            Command::Account(action) => {
                tokio::spawn(crate::accounts::run(action, self.accounts_done.clone()));
            }
            Command::SetPaused(p) => {
                let resumed = self.paused && !p;
                self.paused = p;
                if resumed {
                    push(&self.ui, HostUpdate::Layout(self.host.layout()));
                }
            }
            Command::Shutdown | Command::CheckUpdatesNow => unreachable!("handled by the loop"),
        }
    }
}

async fn sleep_until_opt(deadline: Option<Instant>) {
    match deadline {
        Some(d) => tokio::time::sleep_until(tokio::time::Instant::from_std(d)).await,
        None => std::future::pending::<()>().await,
    }
}

async fn run(
    registry: Arc<WidgetRegistry>,
    specs: Vec<WidgetInstanceSpec>,
    storage: Arc<Mutex<Storage>>,
    ui: slint::Weak<DockWindow>,
    mut rx: mpsc::UnboundedReceiver<Command>,
    updates: Option<(novabar_update::UpdateConfig, std::path::PathBuf)>,
) {
    let update_now = Arc::new(tokio::sync::Notify::new());
    if let Some((cfg, dir)) = updates {
        tokio::spawn(crate::update::checker(cfg, dir, update_now.clone()));
    }
    let monitor = match novabar_monitoring::Monitor::spawn(novabar_monitoring::DEFAULT_INTERVAL) {
        Ok(m) => m,
        Err(e) => {
            tracing::error!(error = %e, "could not start system monitor");
            return;
        }
    };
    let mut snap_rx = monitor.subscribe();
    let (persist_tx, persist_rx) = mpsc::unbounded_channel();
    let (fetch_tx, mut fetch_rx) = mpsc::unbounded_channel();
    let (accounts_tx, mut accounts_rx) = mpsc::unbounded_channel::<String>();
    let persister = tokio::spawn(persistence_task(storage.clone(), persist_rx));

    let snapshot = snap_rx.borrow().clone();
    let mut rt = Runtime {
        monitor,
        scheduler: crate::integrations::Scheduler::new(
            fetch_tx,
            crate::integrations::SecretStore { get: crate::platform::secret_get, set: crate::platform::secret_set },
        ),
        registry,
        host: WidgetHost::new(),
        snapshot,
        ui,
        persist: persist_tx,
        paused: false,
        gallery_open: false,
        pending_state: HashMap::new(),
        state_deadline: None,
        preview_deadline: None,
        accounts_done: accounts_tx,
    };
    {
        let snap = rt.snapshot.clone();
        let ctx = UpdateContext { now: Local::now(), system: &snap };
        for (id, err) in rt.host.load(&rt.registry, &specs, &ctx, Instant::now()) {
            tracing::warn!(instance = %id, error = %err, "problem loading widget");
        }
    }
    push(&rt.ui, HostUpdate::Layout(rt.host.layout()));
    rt.sync_integrations();
    let mut recorder = HistoryRecorder::default();

    loop {
        let tick = sleep_until_opt(rt.host.next_deadline());
        let save = sleep_until_opt(rt.state_deadline);
        let preview = sleep_until_opt(rt.preview_deadline);
        // No new fetches while the dock is hidden.
        let fetch_due = sleep_until_opt(if rt.paused { None } else { rt.scheduler.next_deadline() });
        tokio::select! {
            changed = snap_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                rt.snapshot = snap_rx.borrow_and_update().clone();
                let snap = rt.snapshot.clone();
                let ctx = UpdateContext { now: Local::now(), system: &snap };
                let rows = rt.host.on_system_sample(&ctx);
                rt.push_views(rows);
                if let Some(batch) = recorder.observe(&snap) {
                    let _ = rt.persist.send(PersistJob::History(batch));
                }
            }
            _ = tick => {
                let snap = rt.snapshot.clone();
                let ctx = UpdateContext { now: Local::now(), system: &snap };
                let rows = rt.host.tick(Instant::now(), &ctx);
                rt.push_views(rows);
                rt.after_updates();
            }
            _ = save => rt.flush_state(),
            _ = fetch_due => rt.scheduler.start_due(Instant::now()),
            Some(fetched) = fetch_rx.recv() => {
                if let Some((id, result)) = rt.scheduler.on_result(fetched, Instant::now()) {
                    if let Some(change) = rt.host.deliver(&id, &result) {
                        rt.push_views(vec![change]);
                    }
                    rt.sync_integrations();
                }
            }
            Some(secret) = accounts_rx.recv() => {
                rt.scheduler.secret_changed(&secret, Instant::now());
                if rt.gallery_open {
                    push_gallery(rt.gallery_data(false, None));
                }
            }
            _ = preview => {
                if rt.gallery_open {
                    push_gallery(rt.gallery_data(true, None));
                    rt.preview_deadline = Some(Instant::now() + PREVIEW_REFRESH);
                }
            }
            cmd = rx.recv() => match cmd {
                Some(Command::Shutdown) | None => break,
                Some(Command::CheckUpdatesNow) => update_now.notify_one(),
                Some(cmd) => rt.handle(cmd),
            }
        }
    }

    // Never lose typed text: flush pending state and wait for the queue to drain.
    rt.flush_state();
    drop(rt);
    let _ = persister.await;
}

struct HistoryBatch {
    minute_ts: i64,
    samples: Vec<(&'static str, f64)>,
    prune_before: Option<i64>,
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
