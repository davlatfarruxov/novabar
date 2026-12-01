//! Adapter: a sandboxed plugin instance behaving as a regular [`Widget`].
//! Every reply from the plugin is untrusted and is validated and trimmed here.

use std::sync::Arc;
use std::time::{Duration, Instant};

use novabar_core::{
    ActionOutcome, ConfigError, ConfigField, ControlButton, ControlsView, DataRequest, DataResult, Health, ListItem,
    ListView, Metric, Notification, SystemSnapshot, UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody,
    WidgetDescriptor, WidgetView,
};
use serde_json::{json, Value};

use crate::manifest::{valid_icon, Manifest};
use crate::runtime::{PluginModule, Sandbox};

const MAX_STATE_BYTES: usize = 64 * 1024;
const MAX_DATA_BYTES: usize = 200 * 1024;
const NOTIFY_GAP: Duration = Duration::from_secs(60);

/// A loaded plugin package (shared by all its instances).
pub struct LoadedPlugin {
    pub manifest: Manifest,
    pub module: PluginModule,
    pub descriptor: &'static WidgetDescriptor,
    pub schema: Vec<ConfigField>,
}

pub struct PluginWidget {
    plugin: Arc<LoadedPlugin>,
    sandbox: Option<Sandbox>,
    initialized: bool,
    failed: Option<String>,
    config: Value,
    state: Option<Value>,
    state_changed: bool,
    view: WidgetView,
    fetch: Option<(String, Duration)>,
    notification: Option<Notification>,
    last_notify: Option<Instant>,
}

fn clip(v: Option<&Value>, max: usize) -> String {
    let s = v.and_then(Value::as_str).unwrap_or("");
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn unit(v: Option<&Value>) -> Option<f32> {
    v.and_then(Value::as_f64).filter(|f| f.is_finite()).map(|f| f.clamp(0.0, 1.0) as f32)
}

fn icon(v: Option<&Value>) -> String {
    let s = v.and_then(Value::as_str).unwrap_or("");
    if valid_icon(s) {
        s.to_owned()
    } else {
        "M12 6v8 M12 17v1".into()
    }
}

/// Convert a plugin's `view` object into a [`WidgetView`], trimming everything.
pub fn parse_view(v: &Value) -> WidgetView {
    let health = match v.get("health").and_then(Value::as_str) {
        Some("warning") => Health::Warning,
        Some("critical") => Health::Critical,
        Some("pending") => Health::Pending,
        Some("unsupported") => Health::Unsupported,
        _ => Health::Normal,
    };
    let b = v.get("body");
    let body = match b.and_then(|b| b.get("type")).and_then(Value::as_str) {
        Some("list") => WidgetBody::List(ListView {
            items: b
                .and_then(|b| b.get("items"))
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .take(12)
                        .enumerate()
                        .map(|(i, it)| ListItem {
                            id: i as i32,
                            text: clip(it.get("text"), 120),
                            done: false,
                            secondary: clip(it.get("secondary"), 16),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            placeholder: clip(b.and_then(|b| b.get("placeholder")), 60),
            can_add: false,
            readonly: true,
        }),
        Some("controls") => {
            let b = b.expect("type implies body");
            WidgetBody::Controls(ControlsView {
                headline: clip(b.get("headline"), 60),
                subline: clip(b.get("subline"), 80),
                caption: clip(b.get("caption"), 80),
                buttons: b
                    .get("buttons")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .take(4)
                            .map(|x| ControlButton {
                                id: clip(x.get("id"), 64),
                                icon: icon(x.get("icon")),
                                label: clip(x.get("label"), 40),
                                enabled: x.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                                primary: x.get("primary").and_then(Value::as_bool).unwrap_or(false),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                level: unit(b.get("level")),
            })
        }
        _ => WidgetBody::Metric,
    };
    WidgetView {
        compact: clip(v.get("compact"), 32),
        title: clip(v.get("title"), 32),
        value: clip(v.get("value"), 40),
        detail: clip(v.get("detail"), 120),
        progress: unit(v.get("progress")),
        health,
        history: Vec::new(),
        body,
    }
}

fn metric<T>(m: &Metric<T>, f: impl FnOnce(&T) -> Value) -> Value {
    m.value().map_or(Value::Null, f)
}

/// The readings shared with plugins that hold the `system` permission.
pub fn system_json(s: &SystemSnapshot) -> Value {
    json!({
        "cpu_percent": metric(&s.cpu_percent, |v| json!(v)),
        "cpu_temp_c": metric(&s.cpu_temp_c, |v| json!(v)),
        "memory": metric(&s.memory, |m| json!({"used_bytes": m.used_bytes, "total_bytes": m.total_bytes})),
        "network": metric(&s.network, |n| json!({"rx_bytes_per_sec": n.rx_bytes_per_sec, "tx_bytes_per_sec": n.tx_bytes_per_sec})),
        "gpu_percent": metric(&s.gpu_percent, |v| json!(v)),
        "disk": metric(&s.disk, |d| json!({"used_bytes": d.used_bytes, "total_bytes": d.total_bytes})),
        "battery": metric(&s.battery, |b| json!({"percent": b.percent, "charging": b.charging})),
    })
}

impl PluginWidget {
    pub fn new(plugin: Arc<LoadedPlugin>) -> Self {
        let config = plugin.manifest.check_config(&Value::Null).expect("defaults are valid");
        Self {
            view: WidgetView {
                compact: "…".into(),
                title: plugin.manifest.name.chars().take(32).collect(),
                health: Health::Pending,
                ..Default::default()
            },
            plugin,
            sandbox: None,
            initialized: false,
            failed: None,
            config,
            state: None,
            state_changed: false,
            fetch: None,
            notification: None,
            last_notify: None,
        }
    }

    fn fail(&mut self, why: String) {
        tracing::warn!(plugin = %self.plugin.manifest.id, error = %why, "plugin stopped");
        self.sandbox = None;
        self.fetch = None;
        self.view = WidgetView {
            compact: "Error".into(),
            title: self.plugin.manifest.name.chars().take(32).collect(),
            value: "Stopped".into(),
            detail: why.chars().take(120).collect(),
            health: Health::Critical,
            ..Default::default()
        };
        self.failed = Some(why);
    }

    /// Send one event; returns the plugin's `error` field, if any.
    fn send(&mut self, msg: Value) -> Option<String> {
        if self.failed.is_some() {
            return None;
        }
        if !self.initialized {
            self.initialized = true;
            match self.plugin.module.instantiate() {
                Ok(s) => self.sandbox = Some(s),
                Err(e) => {
                    self.fail(e.to_string());
                    return None;
                }
            }
            let init = json!({"event": "init", "config": self.config, "state": self.state});
            if let Some(e) = self.send(init) {
                self.fail(format!("init failed: {e}"));
                return None;
            }
        }
        let reply = match self.sandbox.as_mut()?.call(&msg) {
            Ok(r) => r,
            Err(e) => {
                self.fail(e.to_string());
                return None;
            }
        };
        self.apply(&reply)
    }

    fn apply(&mut self, r: &Value) -> Option<String> {
        if let Some(v) = r.get("view").filter(|v| v.is_object()) {
            self.view = parse_view(v);
        }
        if let Some(s) = r.get("state").filter(|s| !s.is_null()) {
            let size = serde_json::to_vec(s).map(|b| b.len()).unwrap_or(usize::MAX);
            if size <= MAX_STATE_BYTES && self.state.as_ref() != Some(s) {
                self.state = Some(s.clone());
                self.state_changed = true;
            }
        }
        if let Some(f) = r.get("fetch") {
            self.fetch = self.parse_fetch(f);
        }
        if let Some(n) = r.get("notify").filter(|n| n.is_object()) {
            let quiet = self.last_notify.is_some_and(|t| t.elapsed() < NOTIFY_GAP);
            if !quiet {
                self.last_notify = Some(Instant::now());
                self.notification = Some(Notification { title: clip(n.get("title"), 60), body: clip(n.get("body"), 200) });
            }
        }
        r.get("error").and_then(Value::as_str).map(|e| e.chars().take(200).collect())
    }

    fn parse_fetch(&self, f: &Value) -> Option<(String, Duration)> {
        let url = f.get("url")?.as_str()?;
        let parsed = url::Url::parse(url).ok()?;
        let allowed = url.len() <= 2000
            && parsed.scheme() == "https"
            && parsed.username().is_empty()
            && parsed.port().is_none()
            && parsed.host_str().is_some_and(|h| self.plugin.manifest.permissions.http.iter().any(|a| a == h));
        if !allowed {
            tracing::warn!(plugin = %self.plugin.manifest.id, "plugin asked for a URL outside its permissions");
            return None;
        }
        let secs = f.get("interval_secs").and_then(Value::as_u64).unwrap_or(600).clamp(60, 86_400);
        Some((url.to_owned(), Duration::from_secs(secs)))
    }
}

impl Widget for PluginWidget {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        self.plugin.descriptor
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(self.plugin.manifest.update_secs))
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        let system = if self.plugin.manifest.permissions.system { system_json(ctx.system) } else { Value::Null };
        self.send(json!({
            "event": "update",
            "now_ms": ctx.now.timestamp_millis(),
            "utc_offset_min": ctx.now.offset().local_minus_utc() / 60,
            "system": system,
        }));
    }

    fn view(&self) -> WidgetView {
        self.view.clone()
    }

    fn configure(&mut self, config: &Value) -> Result<(), ConfigError> {
        let checked = self.plugin.manifest.check_config(config).map_err(ConfigError::Invalid)?;
        let previous = std::mem::replace(&mut self.config, checked.clone());
        if self.failed.take().is_some() {
            // Changing settings restarts a stopped plugin.
            self.initialized = false;
        }
        if self.initialized {
            if let Some(e) = self.send(json!({"event": "configure", "config": checked})) {
                self.config = previous;
                return Err(ConfigError::Invalid(e));
            }
        }
        Ok(())
    }

    fn config(&self) -> Value {
        self.config.clone()
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        self.plugin.schema.clone()
    }

    fn state(&self) -> Option<Value> {
        self.state.clone()
    }

    fn restore_state(&mut self, state: &Value) -> Result<(), ConfigError> {
        let size = serde_json::to_vec(state).map(|b| b.len()).unwrap_or(usize::MAX);
        if size > MAX_STATE_BYTES {
            return Err(ConfigError::Invalid("saved plugin data is too large".into()));
        }
        self.state = Some(state.clone());
        Ok(())
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        let WidgetAction::Named(id) = action else { return ActionOutcome::NONE };
        if id.len() > 64 || self.failed.is_some() {
            return ActionOutcome::NONE;
        }
        let before = self.state.clone();
        self.send(json!({"event": "action", "id": id}));
        let changed = self.state != before;
        self.state_changed &= !changed;
        ActionOutcome { view: true, state: changed, ..ActionOutcome::NONE }
    }

    fn data_request(&self) -> Option<DataRequest> {
        let (url, interval) = self.fetch.as_ref()?;
        Some(DataRequest {
            provider: "plugin_http",
            params: json!({"url": url, "hosts": self.plugin.manifest.permissions.http}),
            interval: *interval,
            secret: None,
        })
    }

    fn on_data(&mut self, result: &DataResult) {
        let msg = match result {
            Ok(v) if serde_json::to_vec(v).map(|b| b.len()).unwrap_or(usize::MAX) <= MAX_DATA_BYTES => {
                json!({"event": "data", "ok": v})
            }
            Ok(_) => json!({"event": "data", "error": "response too large"}),
            Err(e) => json!({"event": "data", "error": e.summary()}),
        };
        self.send(msg);
    }

    fn take_notification(&mut self) -> Option<Notification> {
        self.notification.take()
    }

    fn take_state_changed(&mut self) -> bool {
        std::mem::take(&mut self.state_changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::tests::module;
    use chrono::Local;

    /// A plugin that always answers with `reply` (placed in a data segment).
    fn constant(reply: &str) -> PluginModule {
        let escaped: String = reply.bytes().map(|b| format!("\\{b:02x}")).collect();
        module(&format!(
            r#"(module (memory (export "memory") 1)
                (data (i32.const 4096) "{escaped}")
                (func (export "nb_alloc") (param i32) (result i32) (i32.const 1024))
                (func (export "nb_call") (param i32 i32) (result i64) (i64.const {})))"#,
            (4096i64 << 32) | reply.len() as i64
        ))
        .unwrap()
    }

    fn plugin(reply: &str, http: &[&str]) -> Arc<LoadedPlugin> {
        let mut manifest = Manifest::parse(&crate::manifest::tests_support::good()).unwrap();
        manifest.permissions.http = http.iter().map(|s| s.to_string()).collect();
        let descriptor = Box::leak(Box::new(WidgetDescriptor {
            kind: "plugin.test",
            name: "Test",
            category: novabar_core::WidgetCategory::Productivity,
            description: "",
            default_size: novabar_core::WidgetSize::Medium,
            icon: "M0 0",
        }));
        Arc::new(LoadedPlugin { manifest, module: constant(reply), descriptor, schema: vec![] })
    }

    fn tick(w: &mut PluginWidget) {
        let snap = SystemSnapshot::default();
        w.update(&UpdateContext { now: Local::now(), system: &snap });
    }

    #[test]
    fn reply_is_trimmed_and_fetch_is_permission_checked() {
        let long = "x".repeat(500);
        let reply = format!(
            r#"{{"view":{{"compact":"{long}","title":"T","health":"warning","progress":7,
               "body":{{"type":"controls","headline":"H","buttons":[{{"id":"go","icon":"<svg onload>","label":"Go"}}]}}}},
               "fetch":{{"url":"https://api.example.com/v1?q=1","interval_secs":5}},"state":{{"n":1}},
               "notify":{{"title":"Hi","body":"there"}}}}"#
        );
        let mut w = PluginWidget::new(plugin(&reply, &["api.example.com"]));
        tick(&mut w);
        let v = w.view();
        assert_eq!(v.compact.len(), 32);
        assert_eq!((v.health, v.progress), (Health::Warning, Some(1.0)));
        let WidgetBody::Controls(c) = &v.body else { panic!() };
        assert_eq!(c.buttons[0].icon, "M12 6v8 M12 17v1", "non-path icons are replaced");
        let req = w.data_request().unwrap();
        assert_eq!(req.provider, "plugin_http");
        assert_eq!(req.interval, Duration::from_secs(60), "interval floor");
        assert_eq!(req.params["hosts"], json!(["api.example.com"]));
        assert_eq!(w.state(), Some(json!({"n": 1})));
        assert!(w.take_state_changed());
        assert_eq!(w.take_notification().unwrap().title, "Hi");

        for url in ["https://evil.example.org/x", "http://api.example.com/x", "https://api.example.com:8443/x", "https://u:p@api.example.com/"] {
            let reply = format!(r#"{{"view":{{"title":"T"}},"fetch":{{"url":"{url}"}}}}"#);
            let mut w = PluginWidget::new(plugin(&reply, &["api.example.com"]));
            tick(&mut w);
            assert!(w.data_request().is_none(), "{url} must be refused");
        }
    }

    #[test]
    fn a_crash_stops_the_plugin_until_settings_change() {
        let p = plugin("not json", &[]);
        let mut w = PluginWidget::new(p);
        tick(&mut w);
        let v = w.view();
        assert_eq!((v.compact.as_str(), v.health), ("Error", Health::Critical));
        assert!(v.detail.starts_with("invalid reply"), "{}", v.detail);
        assert_eq!(w.on_action(&WidgetAction::Named("x".into())), ActionOutcome::NONE);
        // Changing settings restarts it (and it fails again, visibly).
        w.configure(&json!({"hemisphere": "south"})).unwrap();
        tick(&mut w);
        assert_eq!(w.view().health, Health::Critical);
        assert!(w.configure(&json!({"hemisphere": "mars"})).is_err(), "schema still enforced");
    }

    #[test]
    fn system_readings_only_with_permission() {
        let s = SystemSnapshot { cpu_percent: Metric::Value(12.5), ..Default::default() };
        let j = system_json(&s);
        assert_eq!(j["cpu_percent"], 12.5);
        assert!(j["memory"].is_null(), "unsampled readings are null, never 0");
    }
}
