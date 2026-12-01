//! Widget registry: the catalog of widget kinds that can be instantiated.
//!
//! Widget crates register factories here; the dock only ever talks to the
//! registry, so adding a widget never requires touching the dock.

use std::collections::BTreeMap;

use crate::widget::{ConfigError, Widget, WidgetCategory, WidgetDescriptor};

/// Creates a widget instance of one kind.
#[derive(Clone, Copy)]
pub struct WidgetFactory {
    pub descriptor: &'static WidgetDescriptor,
    pub create: fn() -> Box<dyn Widget>,
}

impl std::fmt::Debug for WidgetFactory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WidgetFactory").field("kind", &self.descriptor.kind).finish()
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum RegistryError {
    #[error("widget kind `{0}` is already registered")]
    Duplicate(String),
    #[error("unknown widget kind `{0}`")]
    UnknownKind(String),
    #[error(transparent)]
    Config(#[from] ConfigError),
}

/// Constructor for kinds known only at run time (WebAssembly plugins).
pub type DynamicCreate = std::sync::Arc<dyn Fn() -> Box<dyn Widget> + Send + Sync>;

#[derive(Clone)]
enum Creator {
    Static(fn() -> Box<dyn Widget>),
    Dynamic(DynamicCreate),
}

#[derive(Clone)]
struct Entry {
    descriptor: &'static WidgetDescriptor,
    create: Creator,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.descriptor.kind)
    }
}

#[derive(Debug, Default)]
pub struct WidgetRegistry {
    factories: BTreeMap<&'static str, Entry>,
}

impl WidgetRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, factory: WidgetFactory) -> Result<(), RegistryError> {
        self.insert(Entry { descriptor: factory.descriptor, create: Creator::Static(factory.create) })
    }

    /// Register a kind whose constructor captures data (a loaded plugin).
    pub fn register_dynamic(
        &mut self,
        descriptor: &'static WidgetDescriptor,
        create: DynamicCreate,
    ) -> Result<(), RegistryError> {
        self.insert(Entry { descriptor, create: Creator::Dynamic(create) })
    }

    fn insert(&mut self, entry: Entry) -> Result<(), RegistryError> {
        let kind = entry.descriptor.kind;
        if self.factories.contains_key(kind) {
            return Err(RegistryError::Duplicate(kind.to_owned()));
        }
        self.factories.insert(kind, entry);
        Ok(())
    }

    pub fn contains(&self, kind: &str) -> bool {
        self.factories.contains_key(kind)
    }

    pub fn descriptor(&self, kind: &str) -> Option<&'static WidgetDescriptor> {
        self.factories.get(kind).map(|f| f.descriptor)
    }

    /// Instantiate a widget and apply its persisted configuration.
    ///
    /// A `null` config means "use defaults".
    pub fn create(
        &self,
        kind: &str,
        config: &serde_json::Value,
    ) -> Result<Box<dyn Widget>, RegistryError> {
        let factory = self
            .factories
            .get(kind)
            .ok_or_else(|| RegistryError::UnknownKind(kind.to_owned()))?;
        let mut widget = match &factory.create {
            Creator::Static(f) => f(),
            Creator::Dynamic(f) => f(),
        };
        if !config.is_null() {
            widget.configure(config)?;
        }
        Ok(widget)
    }

    /// All descriptors, ordered by category then name.
    pub fn catalog(&self) -> Vec<&'static WidgetDescriptor> {
        let mut all: Vec<_> = self.factories.values().map(|f| f.descriptor).collect();
        all.sort_by(|a, b| a.category.cmp(&b.category).then(a.name.cmp(b.name)));
        all
    }

    pub fn by_category(&self, category: WidgetCategory) -> Vec<&'static WidgetDescriptor> {
        self.catalog().into_iter().filter(|d| d.category == category).collect()
    }

    /// Case-insensitive search: substring of name, category or kind, or a
    /// prefix of a word in the description ("cal" finds Calendar, not "local").
    pub fn search(&self, query: &str) -> Vec<&'static WidgetDescriptor> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.catalog();
        }
        self.catalog()
            .into_iter()
            .filter(|d| {
                d.name.to_lowercase().contains(&q)
                    || d.kind.to_lowercase().contains(&q)
                    || d.category.label().to_lowercase().contains(&q)
                    || d.description
                        .to_lowercase()
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| w.starts_with(&q))
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::widget::*;

    pub static DUMMY: WidgetDescriptor = WidgetDescriptor {
        kind: "test.dummy",
        name: "Dummy",
        category: WidgetCategory::Productivity,
        description: "A test widget",
        default_size: WidgetSize::Small,
        icon: "M0 0",
    };

    #[derive(Default)]
    pub struct Dummy {
        pub ticks: u32,
        pub label: String,
    }

    impl Widget for Dummy {
        fn descriptor(&self) -> &'static WidgetDescriptor {
            &DUMMY
        }
        fn update_trigger(&self) -> UpdateTrigger {
            UpdateTrigger::Interval(std::time::Duration::from_secs(1))
        }
        fn update(&mut self, _ctx: &UpdateContext<'_>) {
            self.ticks += 1;
        }
        fn data_request(&self) -> Option<crate::integration::DataRequest> {
            (self.label == "fetch").then(|| crate::integration::DataRequest {
                provider: "test",
                params: serde_json::Value::Null,
                interval: std::time::Duration::from_secs(60),
                secret: None,
            })
        }
        fn on_data(&mut self, result: &crate::integration::DataResult) {
            if let Ok(serde_json::Value::String(s)) = result {
                self.label = s.clone();
            }
        }
        fn view(&self) -> WidgetView {
            WidgetView { compact: self.label.clone(), ..Default::default() }
        }
        fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
            self.label = config
                .get("label")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ConfigError::Invalid("label must be a string".into()))?
                .to_owned();
            Ok(())
        }
        fn config(&self) -> serde_json::Value {
            serde_json::json!({ "label": self.label })
        }
        fn config_schema(&self) -> Vec<ConfigField> {
            vec![
                ConfigField { key: "label", label: "Label", kind: ConfigFieldKind::Choice(&[("one", "One")]) },
                ConfigField { key: "token", label: "Token", kind: ConfigFieldKind::Secret { hint: "" } },
            ]
        }
        fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
            match action {
                WidgetAction::Named(n) if n == "mute" => {
                    ActionOutcome::command(crate::metrics::SystemCommand::ToggleMute)
                }
                _ => ActionOutcome::NONE,
            }
        }
    }

    pub fn factory() -> WidgetFactory {
        WidgetFactory { descriptor: &DUMMY, create: || Box::new(Dummy::default()) }
    }

    #[test]
    fn register_create_search() {
        let mut r = WidgetRegistry::new();
        r.register(factory()).unwrap();
        assert_eq!(r.register(factory()), Err(RegistryError::Duplicate("test.dummy".into())));
        assert!(r.contains("test.dummy"));
        assert_eq!(r.search("DUM").len(), 1);
        assert_eq!(r.search("test").len(), 1, "word prefix in description");
        assert_eq!(r.search("est").len(), 1, "substring of kind `test.dummy`");
        assert_eq!(r.search("widge").len(), 1);
        assert_eq!(r.search("idget").len(), 0, "descriptions match word prefixes only");
        assert_eq!(r.search("nothing").len(), 0);
        assert_eq!(r.by_category(WidgetCategory::System).len(), 0);

        let w = r.create("test.dummy", &serde_json::json!({"label": "hi"})).unwrap();
        assert_eq!(w.view().compact, "hi");
        assert_eq!(w.id(), "test.dummy");
        assert_eq!(w.name(), "Dummy");

        assert!(matches!(r.create("nope", &serde_json::Value::Null), Err(RegistryError::UnknownKind(_))));
        assert!(matches!(
            r.create("test.dummy", &serde_json::json!({"label": 3})),
            Err(RegistryError::Config(_))
        ));
    }
}
