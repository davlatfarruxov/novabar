//! Disk widget: system-volume space (bar) and disk activity (sparkline).

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    format, ConfigError, ConfigField, DiskInfo, IoRate, Metric, UpdateContext, UpdateTrigger,
    Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};

use crate::{pending_view, unsupported_view, usage_health, Thresholds};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.disk",
    name: "Disk Usage",
    category: WidgetCategory::System,
    description: "Free space on the system drive and live read/write activity.",
    default_size: WidgetSize::Medium,
    icon: "M4 6.5h16v11H4z M4 13h16 M16.5 15.25h.01 M7 15.25h5",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Disk::default()) };

const HISTORY: usize = 40;
/// Activity sparkline floor so idle noise stays flat.
const MIN_SCALE: f64 = 1024.0 * 1024.0;

#[derive(Debug)]
pub struct Disk {
    thresholds: Thresholds,
    space: Metric<DiskInfo>,
    io: Metric<IoRate>,
    raw: std::collections::VecDeque<f64>,
}

impl Default for Disk {
    fn default() -> Self {
        // Disks fill up slowly; warn later than CPU/RAM.
        Self {
            thresholds: Thresholds { warn: 85.0, critical: 95.0 },
            space: Metric::Pending,
            io: Metric::Pending,
            raw: Default::default(),
        }
    }
}

impl Widget for Disk {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.space = ctx.system.disk.clone();
        self.io = ctx.system.disk_io;
        if let Metric::Value(r) = self.io {
            if self.raw.len() == HISTORY {
                self.raw.pop_front();
            }
            self.raw.push_back(r.read_bytes_per_sec + r.write_bytes_per_sec);
        }
    }

    fn view(&self) -> WidgetView {
        let d = match &self.space {
            Metric::Value(d) => d,
            Metric::Pending => return pending_view("Disk"),
            Metric::Unsupported => return unsupported_view("Disk", "No disk information"),
        };
        let pct = d.fraction() * 100.0;
        let free = d.total_bytes.saturating_sub(d.used_bytes);
        // Combined read+write activity keeps the line short enough for a card.
        let io = match self.io {
            Metric::Value(r) => format!(" · {}", format::rate(r.read_bytes_per_sec + r.write_bytes_per_sec)),
            _ => String::new(),
        };
        let max = self.raw.iter().copied().fold(MIN_SCALE, f64::max);
        WidgetView {
            compact: format::percent(pct),
            title: novabar_core::t!("Disk {}", d.mount.trim_end_matches(['\\', '/']).trim()).trim().to_owned(),
            value: novabar_core::t!("{} free", format::bytes(free)),
            detail: format!("{}{io}", novabar_core::t!("of {}", format::bytes(d.total_bytes))),
            progress: Some(d.fraction()),
            health: usage_health(pct, self.thresholds.warn, self.thresholds.critical),
            history: self.raw.iter().map(|v| (v / max) as f32).collect(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        if config.as_object().is_some_and(|m| m.is_empty()) {
            return Ok(());
        }
        self.thresholds = Thresholds::parse(config)?;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.thresholds).expect("thresholds serialize")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        Thresholds::schema()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;
    use novabar_core::{Health, SystemSnapshot};

    #[test]
    fn space_and_activity() {
        let mut w = Disk::default();
        let gib = 1u64 << 30;
        let snap = SystemSnapshot {
            disk: Metric::Value(DiskInfo { mount: "C:\\".into(), used_bytes: 900 * gib, total_bytes: 1000 * gib }),
            disk_io: Metric::Value(IoRate { read_bytes_per_sec: 2.0 * 1048576.0, write_bytes_per_sec: 0.0 }),
            ..Default::default()
        };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        let v = w.view();
        assert_eq!(v.title, "Disk C:");
        assert_eq!(v.value, "100 GB free");
        assert_eq!(v.detail, "of 1000 GB · 2.0 MB/s");
        assert_eq!(v.health, Health::Warning, "90% used");
        assert_eq!(v.history, vec![1.0]);
    }

    #[test]
    fn root_mount_title() {
        let mut w = Disk::default();
        let snap = SystemSnapshot {
            disk: Metric::Value(DiskInfo { mount: "/".into(), used_bytes: 1, total_bytes: 4 }),
            ..Default::default()
        };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        assert_eq!(w.view().title, "Disk");
        assert_eq!(w.view().compact, "25%");
    }
}
