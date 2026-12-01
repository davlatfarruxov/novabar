//! Placeholder for a saved widget whose kind is not available (a plugin that
//! was removed or failed to load). It keeps the instance — position, size,
//! configuration and, untouched in the database, its user data — so nothing
//! is lost when the plugin comes back. The user can remove it like any card.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::widget::{
    ConfigError, Health, UpdateContext, UpdateTrigger, Widget, WidgetCategory, WidgetDescriptor, WidgetSize,
    WidgetView,
};

/// One leaked descriptor per missing kind (bounded by the saved layout).
fn descriptor(kind: &str) -> &'static WidgetDescriptor {
    static CACHE: Mutex<Option<HashMap<String, &'static WidgetDescriptor>>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.get_or_insert_with(HashMap::new).entry(kind.to_owned()).or_insert_with(|| {
        Box::leak(Box::new(WidgetDescriptor {
            kind: Box::leak(kind.to_owned().into_boxed_str()),
            name: "Unavailable widget",
            category: WidgetCategory::Productivity,
            description: "This widget's plugin is not installed or failed to load.",
            default_size: WidgetSize::Medium,
            icon: "M12 3.5l9 16h-18z M12 10v4.5 M12 17v.5",
        }))
    })
}

pub struct MissingWidget {
    descriptor: &'static WidgetDescriptor,
    config: serde_json::Value,
}

impl MissingWidget {
    pub fn new(kind: &str, config: serde_json::Value) -> Self {
        Self { descriptor: descriptor(kind), config }
    }
}

impl Widget for MissingWidget {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        self.descriptor
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(std::time::Duration::from_secs(24 * 3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        WidgetView {
            compact: "n/a".into(),
            title: "Unavailable".into(),
            value: "n/a".into(),
            detail: "Its plugin is not installed".into(),
            health: Health::Unsupported,
            ..Default::default()
        }
    }

    /// Settings cannot be edited without the plugin; keep them verbatim.
    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        if *config == self.config {
            Ok(())
        } else {
            Err(ConfigError::Invalid("install the widget's plugin to change its settings".into()))
        }
    }

    fn config(&self) -> serde_json::Value {
        self.config.clone()
    }
}
