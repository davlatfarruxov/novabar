//! Widget host: owns live widget instances and decides when each one updates.
//!
//! The host is deliberately synchronous and clock-injected so the scheduling
//! logic is unit-testable; the application drives it from a Tokio task.
//! It only reports views that actually changed, so the UI re-renders nothing
//! while the machine is idle.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::registry::{RegistryError, WidgetRegistry};
use crate::widget::{
    UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetDescriptor, WidgetSize, WidgetView,
};

/// Persisted description of one widget placed in the dock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetInstanceSpec {
    pub instance_id: String,
    pub kind: String,
    pub size: WidgetSize,
    pub visible: bool,
    pub config: serde_json::Value,
}

/// Static per-instance data the UI needs to lay out the dock.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutEntry {
    pub instance_id: String,
    pub descriptor: &'static WidgetDescriptor,
    pub size: WidgetSize,
    pub view: WidgetView,
}

/// What the UI must apply.
#[derive(Debug, Clone, PartialEq)]
pub enum HostUpdate {
    /// The set or order of widgets changed: rebuild the model.
    Layout(Vec<LayoutEntry>),
    /// Only these rows' views changed (index into the current layout).
    Views(Vec<(usize, WidgetView)>),
}

struct Hosted {
    instance_id: String,
    size: WidgetSize,
    visible: bool,
    widget: Box<dyn Widget>,
    last_view: WidgetView,
    next_due: Option<Instant>,
}

#[derive(Default)]
pub struct WidgetHost {
    widgets: Vec<Hosted>,
}

impl WidgetHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// Instantiate widgets from persisted specs. Invalid entries (unknown kind,
    /// bad config) are skipped and reported rather than aborting startup.
    pub fn load(
        &mut self,
        registry: &WidgetRegistry,
        specs: &[WidgetInstanceSpec],
        ctx: &UpdateContext<'_>,
        now: Instant,
    ) -> Vec<(String, RegistryError)> {
        self.widgets.clear();
        let mut errors = Vec::new();
        for spec in specs {
            match registry.create(&spec.kind, &spec.config) {
                Ok(widget) => self.push(spec.instance_id.clone(), spec.size, spec.visible, widget, ctx, now),
                Err(e) => errors.push((spec.instance_id.clone(), e)),
            }
        }
        errors
    }

    fn push(
        &mut self,
        instance_id: String,
        size: WidgetSize,
        visible: bool,
        mut widget: Box<dyn Widget>,
        ctx: &UpdateContext<'_>,
        now: Instant,
    ) {
        widget.update(ctx);
        let next_due = match widget.update_trigger() {
            UpdateTrigger::Interval(d) => Some(now + d),
            UpdateTrigger::SystemSample => None,
        };
        let last_view = widget.view();
        self.widgets.push(Hosted { instance_id, size, visible, widget, last_view, next_due });
    }

    pub fn len(&self) -> usize {
        self.visible().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn visible(&self) -> impl Iterator<Item = &Hosted> {
        self.widgets.iter().filter(|h| h.visible)
    }

    /// Layout of visible widgets, in dock order.
    pub fn layout(&self) -> Vec<LayoutEntry> {
        self.visible()
            .map(|h| LayoutEntry {
                instance_id: h.instance_id.clone(),
                descriptor: h.widget.descriptor(),
                size: h.size,
                view: h.last_view.clone(),
            })
            .collect()
    }

    /// Specs of all widgets (visible or not) for persistence.
    pub fn specs(&self) -> Vec<WidgetInstanceSpec> {
        self.widgets
            .iter()
            .map(|h| WidgetInstanceSpec {
                instance_id: h.instance_id.clone(),
                kind: h.widget.id().to_owned(),
                size: h.size,
                visible: h.visible,
                config: h.widget.config(),
            })
            .collect()
    }

    /// Earliest instant at which an interval widget is due.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.visible().filter_map(|h| h.next_due).min()
    }

    /// Update all interval widgets that are due at `now`.
    pub fn tick(&mut self, now: Instant, ctx: &UpdateContext<'_>) -> Vec<(usize, WidgetView)> {
        self.update_where(ctx, |h| matches!(h.next_due, Some(due) if due <= now), Some(now))
    }

    /// Update all widgets that subscribe to system samples.
    pub fn on_system_sample(&mut self, ctx: &UpdateContext<'_>) -> Vec<(usize, WidgetView)> {
        self.update_where(
            ctx,
            |h| h.widget.update_trigger() == UpdateTrigger::SystemSample,
            None,
        )
    }

    fn update_where(
        &mut self,
        ctx: &UpdateContext<'_>,
        pred: impl Fn(&Hosted) -> bool,
        now: Option<Instant>,
    ) -> Vec<(usize, WidgetView)> {
        let mut changed = Vec::new();
        for (row, h) in self.widgets.iter_mut().filter(|h| h.visible).enumerate() {
            if !pred(h) {
                continue;
            }
            h.widget.update(ctx);
            if let (Some(now), UpdateTrigger::Interval(d)) = (now, h.widget.update_trigger()) {
                h.next_due = Some(next_after(h.next_due.unwrap_or(now), d, now));
            }
            if let Some(v) = refresh_view(h) {
                changed.push((row, v));
            }
        }
        changed
    }

    /// Route a UI action to a widget by its row in the visible layout.
    pub fn action(&mut self, row: usize, action: &WidgetAction) -> Option<(usize, WidgetView)> {
        let h = self.widgets.iter_mut().filter(|h| h.visible).nth(row)?;
        if h.widget.on_action(action) {
            refresh_view(h).map(|v| (row, v))
        } else {
            None
        }
    }
}

fn refresh_view(h: &mut Hosted) -> Option<WidgetView> {
    let view = h.widget.view();
    if view != h.last_view {
        h.last_view = view.clone();
        Some(view)
    } else {
        None
    }
}

/// Next deadline on the `period` grid strictly after `now`, without drifting
/// and without bursts of catch-up ticks after a sleep/suspend.
fn next_after(prev_due: Instant, period: Duration, now: Instant) -> Instant {
    let next = prev_due + period;
    if next > now {
        next
    } else {
        now + period
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::SystemSnapshot;
    use crate::registry::tests::factory;
    use chrono::Local;

    fn spec(id: &str, label: &str) -> WidgetInstanceSpec {
        WidgetInstanceSpec {
            instance_id: id.into(),
            kind: "test.dummy".into(),
            size: WidgetSize::Small,
            visible: true,
            config: serde_json::json!({ "label": label }),
        }
    }

    #[test]
    fn loads_valid_and_reports_invalid() {
        let mut reg = WidgetRegistry::new();
        reg.register(factory()).unwrap();
        let snap = SystemSnapshot::default();
        let ctx = UpdateContext { now: Local::now(), system: &snap };
        let mut host = WidgetHost::new();
        let mut bad = spec("b", "x");
        bad.kind = "missing".into();
        let mut hidden = spec("c", "hidden");
        hidden.visible = false;
        let errs = host.load(&reg, &[spec("a", "one"), bad, hidden], &ctx, Instant::now());
        assert_eq!(errs.len(), 1);
        assert_eq!(host.len(), 1);
        assert_eq!(host.specs().len(), 2, "hidden widgets are still persisted");
        assert_eq!(host.layout()[0].view.compact, "one");
    }

    #[test]
    fn tick_respects_deadlines_and_suppresses_unchanged_views() {
        let mut reg = WidgetRegistry::new();
        reg.register(factory()).unwrap();
        let snap = SystemSnapshot::default();
        let ctx = UpdateContext { now: Local::now(), system: &snap };
        let t0 = Instant::now();
        let mut host = WidgetHost::new();
        host.load(&reg, &[spec("a", "one")], &ctx, t0);

        assert_eq!(host.next_deadline(), Some(t0 + Duration::from_secs(1)));
        // Not due yet: nothing happens.
        assert!(host.tick(t0 + Duration::from_millis(500), &ctx).is_empty());
        // Due, but the dummy's view does not change -> no UI update.
        assert!(host.tick(t0 + Duration::from_secs(1), &ctx).is_empty());
        assert_eq!(host.next_deadline(), Some(t0 + Duration::from_secs(2)));
        // After a long suspend the next deadline is in the future, no burst.
        host.tick(t0 + Duration::from_secs(100), &ctx);
        assert_eq!(host.next_deadline(), Some(t0 + Duration::from_secs(101)));
    }
}
