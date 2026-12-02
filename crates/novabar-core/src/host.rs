//! Widget host: owns live widget instances and decides when each one updates.
//!
//! The host is deliberately synchronous and clock-injected so the scheduling
//! and editing logic is unit-testable; the application drives it from a Tokio
//! task. It only reports views that actually changed, so the UI re-renders
//! nothing while the machine is idle.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::registry::{RegistryError, WidgetRegistry};
use crate::widget::{
    ConfigError, ConfigField, UpdateContext, UpdateTrigger, Widget, WidgetAction,
    WidgetDescriptor, WidgetSize, WidgetView,
};

/// Persisted description of one widget placed in the dock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetInstanceSpec {
    pub instance_id: String,
    pub kind: String,
    pub size: WidgetSize,
    pub visible: bool,
    pub config: serde_json::Value,
    /// User data (see [`Widget::state`]); stored in its own table.
    #[serde(default)]
    pub state: Option<serde_json::Value>,
}

/// Static per-instance data the UI needs to lay out the dock.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutEntry {
    pub instance_id: String,
    pub descriptor: &'static WidgetDescriptor,
    pub size: WidgetSize,
    pub view: WidgetView,
}

/// Everything the gallery's "My dock" list needs about one instance.
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceInfo {
    pub instance_id: String,
    pub descriptor: &'static WidgetDescriptor,
    pub size: WidgetSize,
    pub visible: bool,
    pub config: serde_json::Value,
    pub schema: Vec<ConfigField>,
}

/// What the UI must apply.
#[derive(Debug, Clone, PartialEq)]
pub enum HostUpdate {
    /// The set or order of widgets changed: rebuild the model.
    Layout(Vec<LayoutEntry>),
    /// Only these rows' views changed (index into the current layout).
    Views(Vec<(usize, WidgetView)>),
}

/// Result of routing an action to a widget.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActionResult {
    pub view: Option<(usize, WidgetView)>,
    /// The layout specs must be persisted (config changed).
    pub config_changed: bool,
    /// `(instance_id, state)` to persist.
    pub state: Option<(String, serde_json::Value)>,
    pub command: Option<crate::metrics::SystemCommand>,
    pub account: Option<crate::widget::AccountAction>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum HostError {
    #[error("no widget instance `{0}`")]
    UnknownInstance(String),
    #[error(transparent)]
    Registry(#[from] RegistryError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("dock is full (max {0} widgets)")]
    Full(usize),
}

/// Upper bound on instances, protecting the dock from runaway configs.
pub const MAX_INSTANCES: usize = 24;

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
    /// Unreadable state is reported but the widget is kept.
    pub fn load(
        &mut self,
        registry: &WidgetRegistry,
        specs: &[WidgetInstanceSpec],
        ctx: &UpdateContext<'_>,
        now: Instant,
    ) -> Vec<(String, HostError)> {
        self.widgets.clear();
        let mut errors = Vec::new();
        for spec in specs.iter().take(MAX_INSTANCES) {
            match registry.create(&spec.kind, &spec.config) {
                Ok(mut widget) => {
                    if let Some(state) = &spec.state {
                        if let Err(e) = widget.restore_state(state) {
                            errors.push((spec.instance_id.clone(), e.into()));
                        }
                    }
                    self.push(spec.instance_id.clone(), spec.size, spec.visible, widget, ctx, now)
                }
                Err(e) => {
                    // Keep unknown kinds (e.g. a removed plugin) as placeholders
                    // so the next layout save does not delete them.
                    if matches!(e, RegistryError::UnknownKind(_)) {
                        let w = Box::new(crate::missing::MissingWidget::new(&spec.kind, spec.config.clone()));
                        self.push(spec.instance_id.clone(), spec.size, spec.visible, w, ctx, now);
                    }
                    errors.push((spec.instance_id.clone(), e.into()))
                }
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

    /// Render a throwaway instance of `kind` with real current data, for the gallery.
    pub fn preview(
        registry: &WidgetRegistry,
        kind: &str,
        ctx: &UpdateContext<'_>,
    ) -> Option<WidgetView> {
        let mut w = registry.create(kind, &serde_json::Value::Null).ok()?;
        w.update(ctx);
        Some(w.view())
    }

    // ---- queries ---------------------------------------------------------

    pub fn len(&self) -> usize {
        self.visible().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn total(&self) -> usize {
        self.widgets.len()
    }

    fn visible(&self) -> impl Iterator<Item = &Hosted> {
        self.widgets.iter().filter(|h| h.visible)
    }

    fn index_of(&self, id: &str) -> Result<usize, HostError> {
        self.widgets
            .iter()
            .position(|h| h.instance_id == id)
            .ok_or_else(|| HostError::UnknownInstance(id.to_owned()))
    }

    /// Index into `widgets` of the `row`-th visible widget.
    fn visible_index(&self, row: usize) -> Option<usize> {
        self.widgets.iter().enumerate().filter(|(_, h)| h.visible).nth(row).map(|(i, _)| i)
    }

    /// Layout of visible widgets, in dock order.
    /// Re-render every widget (e.g. after the interface language changed).
    pub fn refresh_all_views(&mut self) {
        for h in &mut self.widgets {
            h.last_view = h.widget.view();
        }
    }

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

    /// All instances (visible or not), in order, for the gallery.
    pub fn instances(&self) -> Vec<InstanceInfo> {
        self.widgets
            .iter()
            .map(|h| InstanceInfo {
                instance_id: h.instance_id.clone(),
                descriptor: h.widget.descriptor(),
                size: h.size,
                visible: h.visible,
                config: h.widget.config(),
                schema: h.widget.config_schema(),
            })
            .collect()
    }

    /// Layout specs of all widgets for persistence (state is saved separately).
    pub fn specs(&self) -> Vec<WidgetInstanceSpec> {
        self.widgets
            .iter()
            .map(|h| WidgetInstanceSpec {
                instance_id: h.instance_id.clone(),
                kind: h.widget.id().to_owned(),
                size: h.size,
                visible: h.visible,
                config: h.widget.config(),
                state: None,
            })
            .collect()
    }

    pub fn state_of(&self, id: &str) -> Option<serde_json::Value> {
        self.widgets.iter().find(|h| h.instance_id == id).and_then(|h| h.widget.state())
    }

    // ---- editing ---------------------------------------------------------

    /// Append a new visible instance of `kind`. Returns its instance id.
    pub fn add(
        &mut self,
        registry: &WidgetRegistry,
        kind: &str,
        ctx: &UpdateContext<'_>,
        now: Instant,
    ) -> Result<String, HostError> {
        if self.widgets.len() >= MAX_INSTANCES {
            return Err(HostError::Full(MAX_INSTANCES));
        }
        let widget = registry.create(kind, &serde_json::Value::Null)?;
        let size = widget.descriptor().default_size;
        let id = self.fresh_id(kind);
        self.push(id.clone(), size, true, widget, ctx, now);
        Ok(id)
    }

    fn fresh_id(&self, kind: &str) -> String {
        let next = self
            .widgets
            .iter()
            .filter_map(|h| h.instance_id.rsplit_once('#').and_then(|(_, n)| n.parse::<u64>().ok()))
            .max()
            .map_or(0, |n| n + 1);
        format!("{kind}#{next}")
    }

    pub fn remove(&mut self, id: &str) -> Result<(), HostError> {
        let i = self.index_of(id)?;
        self.widgets.remove(i);
        Ok(())
    }

    /// Move an instance to `to` (index among all instances, clamped).
    pub fn move_to(&mut self, id: &str, to: usize) -> Result<(), HostError> {
        let from = self.index_of(id)?;
        let h = self.widgets.remove(from);
        let to = to.min(self.widgets.len());
        self.widgets.insert(to, h);
        Ok(())
    }

    /// Reorder by visible rows (dock drag-and-drop). `to` is the row the item
    /// should occupy after the move. Returns false when nothing changed.
    pub fn move_visible(&mut self, from_row: usize, to_row: usize) -> bool {
        let rows = self.len();
        if from_row >= rows || from_row == to_row.min(rows.saturating_sub(1)) {
            return false;
        }
        let to_row = to_row.min(rows - 1);
        let (Some(from), Some(target)) = (self.visible_index(from_row), self.visible_index(to_row)) else {
            return false;
        };
        // Moving right: the target shifts left by one when `from` is removed,
        // so inserting at its old index lands just after it. Moving left: the
        // target is unaffected, so inserting at its index lands just before it.
        let h = self.widgets.remove(from);
        self.widgets.insert(target, h);
        true
    }

    pub fn set_size(&mut self, id: &str, size: WidgetSize) -> Result<bool, HostError> {
        let i = self.index_of(id)?;
        let changed = self.widgets[i].size != size;
        self.widgets[i].size = size;
        Ok(changed)
    }

    pub fn set_visible(&mut self, id: &str, visible: bool) -> Result<bool, HostError> {
        let i = self.index_of(id)?;
        let changed = self.widgets[i].visible != visible;
        self.widgets[i].visible = visible;
        Ok(changed)
    }

    /// Set one config key (validated by the widget; rolled back on error).
    pub fn configure_field(
        &mut self,
        id: &str,
        key: &str,
        value: serde_json::Value,
        ctx: &UpdateContext<'_>,
    ) -> Result<(), HostError> {
        let i = self.index_of(id)?;
        let h = &mut self.widgets[i];
        match h.widget.config_schema().iter().find(|f| f.key == key) {
            None => return Err(ConfigError::Invalid(format!("unknown option `{key}`")).into()),
            Some(f) if matches!(f.kind, crate::widget::ConfigFieldKind::Secret { .. } | crate::widget::ConfigFieldKind::Account { .. }) => {
                return Err(ConfigError::Invalid("secrets are stored in the credential vault, not config".into()).into())
            }
            Some(_) => {}
        }
        let previous = h.widget.config();
        let mut next = match &previous {
            serde_json::Value::Object(m) => m.clone(),
            _ => serde_json::Map::new(),
        };
        next.insert(key.to_owned(), value);
        if let Err(e) = h.widget.configure(&serde_json::Value::Object(next)) {
            let _ = h.widget.configure(&previous);
            return Err(e.into());
        }
        h.widget.update(ctx);
        h.last_view = h.widget.view();
        Ok(())
    }

    /// Collect alerts raised by any widget (visible or not) since the last call.
    pub fn drain_notifications(&mut self) -> Vec<crate::widget::Notification> {
        self.widgets.iter_mut().filter_map(|h| h.widget.take_notification()).collect()
    }

    /// States that changed outside an action since the last call (e.g. a
    /// timer finished, a daily reset), for persistence.
    pub fn take_changed_states(&mut self) -> Vec<(String, serde_json::Value)> {
        self.widgets
            .iter_mut()
            .filter_map(|h| {
                if h.widget.take_state_changed() {
                    h.widget.state().map(|s| (h.instance_id.clone(), s))
                } else {
                    None
                }
            })
            .collect()
    }

    // ---- external data -----------------------------------------------------

    /// Data requests of visible widgets, keyed by instance id.
    pub fn data_requests(&self) -> Vec<(String, crate::integration::DataRequest)> {
        self.visible()
            .filter_map(|h| h.widget.data_request().map(|r| (h.instance_id.clone(), r)))
            .collect()
    }

    /// Deliver fetched data to an instance. Returns the changed row, if visible.
    pub fn deliver(
        &mut self,
        instance_id: &str,
        result: &crate::integration::DataResult,
    ) -> Option<(usize, WidgetView)> {
        let (row, h) = self
            .widgets
            .iter_mut()
            .filter(|h| h.visible)
            .enumerate()
            .find(|(_, h)| h.instance_id == instance_id)?;
        h.widget.on_data(result);
        refresh_view(h).map(|v| (row, v))
    }

    // ---- updates ---------------------------------------------------------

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
    pub fn action(&mut self, row: usize, action: &WidgetAction) -> ActionResult {
        let Some(h) = self.widgets.iter_mut().filter(|h| h.visible).nth(row) else {
            return ActionResult::default();
        };
        let outcome = h.widget.on_action(action);
        ActionResult {
            view: if outcome.view { refresh_view(h).map(|v| (row, v)) } else { None },
            config_changed: outcome.config,
            state: if outcome.state {
                h.widget.state().map(|s| (h.instance_id.clone(), s))
            } else {
                None
            },
            command: outcome.command,
            account: outcome.account,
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
            state: None,
        }
    }

    fn setup(specs: &[WidgetInstanceSpec]) -> (WidgetRegistry, WidgetHost) {
        let mut reg = WidgetRegistry::new();
        reg.register(factory()).unwrap();
        let snap = SystemSnapshot::default();
        let ctx = UpdateContext { now: Local::now(), system: &snap };
        let mut host = WidgetHost::new();
        assert!(host.load(&reg, specs, &ctx, Instant::now()).is_empty());
        (reg, host)
    }

    fn order(host: &WidgetHost) -> Vec<String> {
        host.specs().into_iter().map(|s| s.instance_id).collect()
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
        let mut invalid = spec("d", "x");
        invalid.config = serde_json::json!({"label": 5});
        let errs = host.load(&reg, &[spec("a", "one"), bad, hidden, invalid], &ctx, Instant::now());
        assert_eq!(errs.len(), 2);
        assert_eq!(host.len(), 2, "the unknown kind is kept as a placeholder");
        let specs = host.specs();
        assert_eq!(specs.len(), 3, "hidden widgets are still persisted");
        assert_eq!((specs[1].kind.as_str(), &specs[1].config), ("missing", &serde_json::json!({"label": "x"})));
        assert_eq!(host.layout()[0].view.compact, "one");
        assert_eq!(host.layout()[1].view.title, "Unavailable");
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
        assert!(host.tick(t0 + Duration::from_millis(500), &ctx).is_empty());
        assert!(host.tick(t0 + Duration::from_secs(1), &ctx).is_empty());
        assert_eq!(host.next_deadline(), Some(t0 + Duration::from_secs(2)));
        host.tick(t0 + Duration::from_secs(100), &ctx);
        assert_eq!(host.next_deadline(), Some(t0 + Duration::from_secs(101)));
    }

    #[test]
    fn add_remove_and_unique_ids() {
        let (reg, mut host) = setup(&[spec("test.dummy#4", "a")]);
        let snap = SystemSnapshot::default();
        let ctx = UpdateContext { now: Local::now(), system: &snap };
        let id = host.add(&reg, "test.dummy", &ctx, Instant::now()).unwrap();
        assert_eq!(id, "test.dummy#5");
        assert_eq!(host.len(), 2);
        assert!(matches!(host.add(&reg, "nope", &ctx, Instant::now()), Err(HostError::Registry(_))));
        host.remove(&id).unwrap();
        assert_eq!(host.remove(&id), Err(HostError::UnknownInstance(id)));
        assert_eq!(host.len(), 1);
    }

    #[test]
    fn capacity_is_enforced() {
        let specs: Vec<_> = (0..MAX_INSTANCES).map(|i| spec(&format!("x#{i}"), "a")).collect();
        let (reg, mut host) = setup(&specs);
        let snap = SystemSnapshot::default();
        let ctx = UpdateContext { now: Local::now(), system: &snap };
        assert_eq!(host.add(&reg, "test.dummy", &ctx, Instant::now()), Err(HostError::Full(MAX_INSTANCES)));
    }

    #[test]
    fn move_visible_skips_hidden_widgets() {
        let mut hidden = spec("h", "h");
        hidden.visible = false;
        let (_, mut host) = setup(&[spec("a", "a"), hidden, spec("b", "b"), spec("c", "c")]);
        // visible rows: a b c. Drag a to the end.
        assert!(host.move_visible(0, 2));
        assert_eq!(host.layout().iter().map(|e| e.instance_id.as_str()).collect::<Vec<_>>(), ["b", "c", "a"]);
        // Drag a back to the front.
        assert!(host.move_visible(2, 0));
        assert_eq!(host.layout().iter().map(|e| e.instance_id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        // Middle move.
        assert!(host.move_visible(2, 1));
        assert_eq!(host.layout().iter().map(|e| e.instance_id.as_str()).collect::<Vec<_>>(), ["a", "c", "b"]);
        assert!(!host.move_visible(1, 1), "no-op");
        assert!(!host.move_visible(9, 0), "out of range");
        assert_eq!(order(&host).len(), 4, "hidden widget kept");
    }

    #[test]
    fn move_to_size_and_visibility() {
        let (_, mut host) = setup(&[spec("a", "a"), spec("b", "b"), spec("c", "c")]);
        host.move_to("c", 0).unwrap();
        assert_eq!(order(&host), ["c", "a", "b"]);
        host.move_to("c", 99).unwrap();
        assert_eq!(order(&host), ["a", "b", "c"]);
        assert_eq!(host.set_size("a", WidgetSize::Large), Ok(true));
        assert_eq!(host.set_size("a", WidgetSize::Large), Ok(false));
        assert_eq!(host.set_visible("b", false), Ok(true));
        assert_eq!(host.len(), 2);
        assert_eq!(host.instances().len(), 3);
        assert_eq!(host.instances()[0].size, WidgetSize::Large);
    }

    #[test]
    fn action_passes_system_commands_through() {
        let (_, mut host) = setup(&[spec("a", "one")]);
        let r = host.action(0, &WidgetAction::Named("mute".into()));
        assert_eq!(r.command, Some(crate::metrics::SystemCommand::ToggleMute));
        assert_eq!(r.view, None);
        assert_eq!(host.action(5, &WidgetAction::Named("mute".into())), ActionResult::default(), "bad row");
    }

    #[test]
    fn data_requests_and_delivery() {
        let mut hidden = spec("h", "fetch");
        hidden.visible = false;
        let (_, mut host) = setup(&[spec("a", "fetch"), spec("b", "plain"), hidden]);
        let reqs = host.data_requests();
        assert_eq!(reqs.len(), 1, "only visible widgets that ask");
        assert_eq!(reqs[0].0, "a");
        let changed = host.deliver("a", &Ok(serde_json::json!("hello")));
        assert_eq!(changed.map(|(row, v)| (row, v.compact)), Some((0, "hello".to_owned())));
        assert_eq!(host.deliver("a", &Ok(serde_json::json!("hello"))), None, "unchanged view");
        assert_eq!(host.deliver("zzz", &Ok(serde_json::json!(1))), None);
    }

    #[test]
    fn configure_field_validates_and_rolls_back() {
        let (_, mut host) = setup(&[spec("a", "one")]);
        let snap = SystemSnapshot::default();
        let ctx = UpdateContext { now: Local::now(), system: &snap };
        host.configure_field("a", "label", serde_json::json!("two"), &ctx).unwrap();
        assert_eq!(host.layout()[0].view.compact, "two");
        assert!(host.configure_field("a", "label", serde_json::json!(5), &ctx).is_err());
        assert_eq!(host.instances()[0].config["label"], "two", "rolled back");
        assert!(host.configure_field("a", "bogus", serde_json::json!(1), &ctx).is_err());
        assert!(host.configure_field("a", "token", serde_json::json!("sk-x"), &ctx).is_err(), "secrets never go to config");
    }
}
